//! HTTP requests through a Service's Pod, and read-only SQL over Pod exec.

use std::time::Duration;

use bytes::Bytes;
use http::{Method, Request};
use http_body_util::{BodyExt as _, Full, Limited};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use k8s_openapi::api::core::v1::{Pod, Service};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kube::api::{AttachParams, ListParams};
use kube::{Api, ResourceExt as _};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};

use super::{Context, deadline, labels};
use crate::Result;

/// One HTTP assertion.
#[derive(Debug)]
pub(crate) struct Http<'a> {
    /// The Service name.
    pub(crate) service: &'a str,
    /// The Service port.
    pub(crate) port: u16,
    /// The request target.
    pub(crate) path: &'a str,
    /// The JSON body of a POST, or none for a GET.
    pub(crate) post: Option<&'a str>,
    /// Expected response status.
    pub(crate) status: u16,
    /// Text the response body must contain.
    pub(crate) contains: &'a str,
}

impl Http<'_> {
    /// Waits for the Service to answer with the expected response.
    pub(crate) async fn check(&self, ctx: &Context<'_>, seconds: u64) -> Result {
        let end = deadline(seconds);
        let mut delay = Duration::from_millis(250);
        let mut answer = None;
        loop {
            let error = match timeout_at(end.min(deadline(5)), self.request(ctx)).await {
                Ok(Ok(())) => return Ok(()),
                Ok(Err(error)) => error,
                Err(error) => error.into(),
            };
            if Instant::now() >= end {
                // The end cuts the last attempt short. The one before it says what is wrong.
                let error = answer.unwrap_or(error);
                return Err(format!("{}:{}{}: {error}", self.service, self.port, self.path).into());
            }
            answer = Some(error);
            sleep_until(end.min(Instant::now() + delay)).await;
            delay = (delay * 2).min(Duration::from_secs(2));
        }
    }

    /// Sends the POST with a pause before the last byte of its body, and compares the status.
    pub(crate) async fn check_slow(&self, ctx: &Context<'_>, pause: Duration) -> Result {
        let (pod, port) = self.target(ctx).await?;
        let mut forward = ctx.pods().portforward(&pod, &[port]).await?;
        let mut stream = forward
            .take_stream(port)
            .ok_or("port-forward has no stream")?;
        let body = self.post.unwrap_or_default();
        let (sent, last) = body.split_at(body.len().saturating_sub(1));
        let request = format!(
            "POST {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{sent}",
            self.path,
            body.len()
        );
        stream.write_all(request.as_bytes()).await?;
        sleep(pause).await;
        // A proxy that gave up has answered already and may have closed the connection.
        let written = stream.write_all(last.as_bytes()).await;
        let mut answer = Vec::new();
        let read = timeout(Duration::from_secs(30), stream.read_to_end(&mut answer)).await;
        forward.abort();
        let answer = String::from_utf8_lossy(&answer);
        let status = answer.lines().next().unwrap_or_default();
        if status.starts_with(&format!("HTTP/1.1 {} ", self.status)) {
            return Ok(());
        }
        Err(format!(
            "{}:{}{} with a pause of {pause:?}: {status:?}, expected {} (write: {written:?}, read: {read:?})",
            self.service, self.port, self.path, self.status
        )
        .into())
    }

    /// Forwards one connection to the pod and compares the HTTP response.
    async fn request(&self, ctx: &Context<'_>) -> Result {
        let (pod, port) = self.target(ctx).await?;
        let mut forward = ctx.pods().portforward(&pod, &[port]).await?;
        let stream = forward
            .take_stream(port)
            .ok_or("port-forward has no stream")?;
        let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await?;
        let mut request = Request::builder()
            .uri(self.path)
            .header("Host", "localhost");
        if self.post.is_some() {
            request = request
                .method(Method::POST)
                .header("Content-Type", "application/json");
        }
        let request = request.body(Full::new(Bytes::copy_from_slice(
            self.post.unwrap_or_default().as_bytes(),
        )))?;
        let result = tokio::select! {
            biased;
            response = async {
                let response = sender.send_request(request).await?;
                let status = response.status().as_u16();
                let body = Limited::new(response.into_body(), 4 << 20).collect().await?.to_bytes();
                if status == self.status && String::from_utf8_lossy(&body).contains(self.contains) {
                    Ok(())
                } else {
                    Err(format!("HTTP {status}, expected {} and a body containing {:?}", self.status, self.contains).into())
                }
            } => response,
            result = connection => {
                result?;
                Err("HTTP connection closed before the response".into())
            }
        };
        forward.abort();
        result
    }

    /// Resolves a Service port and selector to a ready Pod and container port.
    async fn target(&self, ctx: &Context<'_>) -> Result<(String, u16)> {
        let services = Api::<Service>::namespaced(ctx.cluster.client().clone(), &ctx.namespace);
        let spec = services
            .get(self.service)
            .await?
            .spec
            .ok_or("Service has no spec")?;
        let selector = spec
            .selector
            .filter(|selector| !selector.is_empty())
            .ok_or("Service has no Pod selector")?;
        let service_port = spec
            .ports
            .into_iter()
            .flatten()
            .find(|port| port.port == i32::from(self.port))
            .ok_or("Service does not expose the requested port")?;
        let pod = ctx
            .pods()
            .list(&ListParams::default().labels(&labels(&selector)))
            .await?
            .items
            .into_iter()
            .find(|pod| {
                pod.metadata.deletion_timestamp.is_none()
                    && pod
                        .status
                        .as_ref()
                        .and_then(|status| status.conditions.as_ref())
                        .is_some_and(|conditions| {
                            conditions
                                .iter()
                                .any(|c| c.type_ == "Ready" && c.status == "True")
                        })
            })
            .ok_or("Service has no ready Pod")?;
        let port = match service_port.target_port {
            Some(IntOrString::Int(port)) => port,
            Some(IntOrString::String(name)) => {
                pod.spec
                    .as_ref()
                    .into_iter()
                    .flat_map(|spec| &spec.containers)
                    .flat_map(|container| container.ports.as_ref().into_iter().flatten())
                    .find(|port| port.name.as_deref() == Some(&name))
                    .ok_or("Pod does not have the named Service target port")?
                    .container_port
            }
            None => service_port.port,
        };
        Ok((pod.name_any(), u16::try_from(port)?))
    }
}

impl Context<'_> {
    /// Reads one scalar on the CloudNativePG primary in a read-only transaction.
    pub(crate) async fn postgres(
        &self,
        cluster: &str,
        database: &str,
        query: &str,
        expected: &str,
        seconds: u64,
    ) -> Result {
        let selector = format!("cnpg.io/cluster={cluster},cnpg.io/instanceRole=primary");
        let pods = self
            .pods()
            .list(&ListParams::default().labels(&selector))
            .await?
            .items;
        let [primary] = pods.as_slice() else {
            return Err(format!("expected one CloudNativePG primary for {cluster}").into());
        };
        let query = select(query)?;
        let statement = format!(
            "SET statement_timeout = {}; BEGIN READ ONLY; {query}; COMMIT;",
            u128::from(seconds) * 1000
        );
        let args = [
            "psql",
            "-U",
            "postgres",
            "-d",
            database,
            "-v",
            "ON_ERROR_STOP=1",
            "-qAtc",
            &statement,
        ];
        let output = self
            .exec(&primary.name_any(), "postgres", args, seconds)
            .await?;
        compare(&output, expected)
    }

    /// Reads one scalar on the first MariaDB member in a read-only transaction.
    pub(crate) async fn mariadb(
        &self,
        name: &str,
        database: &str,
        query: &str,
        expected: &str,
        seconds: u64,
    ) -> Result {
        let query = select(query)?;
        let statement = format!(
            "SET SESSION max_statement_time = {seconds}; START TRANSACTION READ ONLY; {query}; COMMIT;"
        );
        let args = [
            "bash",
            "-c",
            r#"MYSQL_PWD="$MARIADB_ROOT_PASSWORD" exec mariadb -u root -D "$1" -N -B -e "$2""#,
            "select",
            database,
            &statement,
        ];
        let output = self
            .exec(&format!("{name}-0"), "mariadb", args, seconds)
            .await?;
        compare(&output, expected)
    }

    /// Runs a command and requires a successful exit status.
    pub(crate) async fn exec<const N: usize>(
        &self,
        pod: &str,
        container: &str,
        args: [&str; N],
        seconds: u64,
    ) -> Result<String> {
        let mut process = self
            .pods()
            .exec(pod, args, &AttachParams::default().container(container))
            .await?;
        let io = async {
            let mut stdout = process.stdout().ok_or("exec has no stdout")?;
            let mut stderr = process.stderr().ok_or("exec has no stderr")?;
            let status = process.take_status().ok_or("exec has no status channel")?;
            let mut out = String::new();
            let mut err = String::new();
            let (stdout, stderr, status) = tokio::join!(
                stdout.read_to_string(&mut out),
                stderr.read_to_string(&mut err),
                status
            );
            stdout?;
            stderr?;
            if status.is_none_or(|status| status.status.as_deref() != Some("Success")) {
                return Err(format!("exec in {pod}/{container} failed: {err}").into());
            }
            Ok(out)
        };
        match timeout(Duration::from_secs(seconds), io).await {
            Ok(result) => {
                process.join().await?;
                result
            }
            Err(error) => {
                process.abort();
                Err(error.into())
            }
        }
    }

    /// The Pod API for the current check namespace.
    pub(crate) fn pods(&self) -> Api<Pod> {
        Api::namespaced(self.cluster.client().clone(), &self.namespace)
    }

    /// Finds a Pod of the named application.
    pub(crate) async fn app_pod(&self, app: &str) -> Result<String> {
        let selector = ListParams::default().labels(&format!("app.kubernetes.io/name={app}"));
        let pods = self.pods().list(&selector).await?;
        let client = pods
            .items
            .first()
            .ok_or_else(|| format!("{app} has no Pod"))?;
        Ok(client.name_any())
    }

    /// Fails unless the Python app `app` can connect to the password port of the `Dragonfly`
    /// `name`, and cannot connect to its admin port, which asks for no password.
    pub(crate) async fn admin_port_closed(&self, app: &str, name: &str) -> Result {
        const CONNECT: &str = "
import socket, sys
host = sys.argv[1]
socket.create_connection((host, 6379), 5).close()
try:
    socket.create_connection((host, 9999), 5)
except OSError:
    sys.exit()
sys.exit('port 9999 is open')
";
        let client = self.app_pod(app).await?;
        let member = self.pods().get(&format!("{name}-0")).await?;
        let host = member.status.and_then(|s| s.pod_ip);
        let host = host.ok_or_else(|| format!("{name} has no address"))?;
        let args = ["python3", "-c", CONNECT, &host];
        self.exec(&client, app, args, 60).await?;
        Ok(())
    }
}

/// Allows a single SELECT, with no statement separators or comments.
fn select(query: &str) -> Result<&str> {
    let query = query.trim().trim_end_matches(';');
    if !query.starts_with("SELECT ")
        || query.contains(';')
        || query.contains("--")
        || query.contains("/*")
    {
        return Err("expected one SELECT statement".into());
    }
    Ok(query)
}

/// Compares command output after trimming the client's trailing newline.
fn compare(output: &str, expected: &str) -> Result {
    if output.trim() != expected {
        return Err(format!("SQL result {:?}, expected {expected:?}", output.trim()).into());
    }
    Ok(())
}
