//! Waits on one Kubernetes object.

use std::time::Duration;

use k8s_openapi::jiff::Timestamp;
use kube::runtime::wait::await_condition;
use kube_core::{ApiResource, DynamicObject};
use serde::Deserialize;
use tokio::time::{Instant, timeout, timeout_at};
use zeabur_catalog_engine::progress::{Progress, object_progress};
use zeabur_catalog_engine::readiness::GenericStatus;

use crate::{KubeCluster, RunError};

fn last_state(resource: &ApiResource, object: &DynamicObject) -> String {
    #[derive(Deserialize)]
    struct Body {
        status: GenericStatus,
    }
    let Ok(Body { status }) = Body::deserialize(&object.data) else {
        return "found, without a status".to_owned();
    };
    let progress = match object_progress(
        &resource.group,
        &resource.kind,
        Some(object),
        Timestamp::now(),
    ) {
        Progress::Pending => "pending".to_owned(),
        Progress::Ready => "ready".to_owned(),
        Progress::Waiting(on) => format!("waiting for {on}"),
        Progress::Failed(why) => format!("failed: {why}"),
    };
    let conditions = status.conditions.into_iter().map(|condition| {
        let details = [condition.reason, condition.message].into_iter().flatten();
        std::iter::once(format!("{}={}", condition.type_, condition.status))
            .chain(details)
            .collect::<Vec<_>>()
            .join(": ")
    });
    std::iter::once(progress)
        .chain(conditions)
        .collect::<Vec<_>>()
        .join("; ")
}

/// Waits until the engine's kstatus readiness marks the object current.
///
/// # Errors
///
/// The watch fails, or the object does not become current by the deadline.
pub async fn ready(
    cluster: &KubeCluster,
    resource: &ApiResource,
    namespace: Option<&str>,
    name: &str,
    deadline: Instant,
) -> Result<DynamicObject, RunError> {
    until(cluster, resource, namespace, name, deadline, |object| {
        object_progress(
            &resource.group,
            &resource.kind,
            Some(object),
            Timestamp::now(),
        ) == Progress::Ready
    })
    .await
}

/// Waits until a named object exists and passes `condition`.
///
/// # Errors
///
/// The watch fails, or no object passes the condition by the deadline.
pub async fn until(
    cluster: &KubeCluster,
    resource: &ApiResource,
    namespace: Option<&str>,
    name: &str,
    deadline: Instant,
    condition: impl Fn(&DynamicObject) -> bool + Send + Sync,
) -> Result<DynamicObject, RunError> {
    let api = cluster.api(resource, namespace);
    let what = format!("{}/{name}", api.resource_url());
    let wait = await_condition(api.clone(), name, move |object: Option<&DynamicObject>| {
        object.is_some_and(&condition)
    });
    let Ok(result) = timeout_at(deadline, wait).await else {
        // The last state says why the wait failed.
        let last = match timeout(Duration::from_secs(5), api.get_opt(name)).await {
            Ok(Ok(Some(object))) => last_state(resource, &object),
            Ok(Ok(None)) => "not found".to_owned(),
            Ok(Err(error)) => error.to_string(),
            Err(_) => "the last read timed out".to_owned(),
        };
        return Err(RunError::Deadline(format!(
            "waiting for {what}; last seen: {last}"
        )));
    };
    result
        .map_err(|e| RunError::Watch {
            what: what.clone(),
            error: e.to_string(),
        })?
        .ok_or_else(|| RunError::Watch {
            what,
            error: "object disappeared".to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::core::v1::Secret;
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn a_timeout_names_the_secret_without_its_values() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let uri = format!("http://{}", listener.local_addr().unwrap())
            .parse()
            .unwrap();
        let cluster = KubeCluster::new(kube::Client::try_from(kube::Config::new(uri)).unwrap());
        let server = tokio::spawn(async move {
            let secret = json!({
                "apiVersion": "v1", "kind": "Secret", "metadata": {"name": "login"},
                "data": {"password": "c2VjcmV0"}, "stringData": {"key": "private"},
            });
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut lines = BufReader::new(&mut socket).lines();
                let Ok(Some(request)) = lines.next_line().await else {
                    continue;
                };
                while matches!(lines.next_line().await, Ok(Some(line)) if !line.is_empty()) {}
                let body = if request.contains("/secrets/login") {
                    secret.to_string()
                } else if request.contains("watch=true") {
                    // The watch stays open without an event.
                    tokio::spawn(async move {
                        let _open = socket;
                        std::future::pending::<()>().await;
                    });
                    continue;
                } else {
                    json!({
                        "apiVersion": "v1", "kind": "SecretList",
                        "metadata": {"resourceVersion": "1"}, "items": [secret]
                    })
                    .to_string()
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let resource = ApiResource::erase::<Secret>(&());
        let error = until(
            &cluster,
            &resource,
            Some("test"),
            "login",
            Instant::now() + Duration::from_millis(100),
            |_| false,
        )
        .await
        .unwrap_err();
        server.abort();
        let RunError::Deadline(message) = error else {
            panic!("{error}")
        };
        assert_eq!(
            message,
            "waiting for /api/v1/namespaces/test/secrets/login; last seen: found, without a status"
        );
    }

    #[test]
    fn last_state_shows_progress_and_only_condition_details() {
        let resource = ApiResource::erase::<Secret>(&());
        let object = DynamicObject::new("login", &resource).data(json!({
            "spec": {"token": "hidden"},
            "status": {"other": "hidden", "conditions": [{
                "type": "Ready", "status": "False", "reason": "Starting", "message": "please wait", "other": "hidden"
            }]}
        }));
        let state = last_state(&resource, &object);
        assert!(state.starts_with("waiting for Secret login: NotReady"));
        assert!(state.contains("Ready=False: Starting: please wait"));
        assert!(!state.contains("hidden"));
    }
}
