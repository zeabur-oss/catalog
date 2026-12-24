//! Test data for crowdsec.

use std::time::Duration;

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::{Pod, Service};
use kube::api::{
    ApiResource, DynamicObject, GroupVersionKind, ListParams, LogParams, Patch, PatchParams,
};
use kube::{Api, ResourceExt as _};
use serde_json::json;
use tokio::time::{Instant, sleep};
use zeabur_catalog_engine::steps::dynamic;

use super::ComponentTest;
use crate::checks::{Context, Http, deadline, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        security: "privileged",
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    const AGENTS: &str = "k8s-app=crowdsec,type=agent";
    // The DaemonSet can still be starting its agents when the install's health checks pass.
    ctx.all(Some("crowdsec"), "pod", AGENTS, 300, |o| {
        typed::<Pod>(o, ready)
    })
    .await?;
    let agents = Api::<Pod>::namespaced(ctx.cluster.client().clone(), "crowdsec");
    let agent = agents
        .list(&ListParams::default().labels(AGENTS))
        .await?
        .items
        .into_iter()
        .next()
        .ok_or("CrowdSec has no agent Pod")?;
    let node = agent
        .spec
        .as_ref()
        .and_then(|spec| spec.node_name.clone())
        .ok_or("agent Pod has no node")?;
    let mut restart: Job = serde_saphyr::from_str(RESTART)?;
    let spec = restart
        .spec
        .as_mut()
        .and_then(|job| job.template.spec.as_mut())
        .ok_or("restart Job has no Pod spec")?;
    spec.node_name = Some(node);
    ctx.apply_object(dynamic(&restart)?).await?;
    ctx.ready(None, "job/agent-restart", 480).await?;
    // The Job completes once an agent runs in a new sandbox on the node.
    ctx.all(Some("crowdsec"), "pod", AGENTS, 480, |o| {
        typed::<Pod>(o, ready)
    })
    .await?;
    traefik_logs_requests(ctx).await
}

/// The Traefik Services a cluster can have: the catalog's, then K3s's and RKE2's packaged one.
const TRAEFIK: [(&str, &str); 3] = [
    ("traefik", "traefik"),
    ("kube-system", "traefik"),
    ("kube-system", "rke2-traefik"),
];

/// A route to Traefik's own `noop` service. The middlewares of an entry point run only for a
/// request that matches a route. RKE2's Traefik ignores a route without a class.
const ROUTE: &str = "apiVersion: traefik.io/v1alpha1
kind: IngressRoute
metadata: {name: crowdsec, namespace: catalog-smoke}
spec:
  ingressClassName: traefik
  entryPoints: [web]
  routes:
    - kind: Rule
      match: Path(`/catalog-e2e-crowdsec`)
      services: [{kind: TraefikService, name: noop@internal}]
";

/// What `noop` answers.
const SERVED: u16 = 418;

/// Traefik writes a request to the JSON access log that the agents read.
async fn traefik_logs_requests(ctx: &mut Context<'_>) -> Result {
    const PATH: &str = "/catalog-e2e-crowdsec";
    let mut found = None;
    for (namespace, name) in TRAEFIK {
        let services = Api::<Service>::namespaced(ctx.cluster.client().clone(), namespace);
        if let Some(service) = services.get_opt(name).await? {
            found = Some((namespace, service));
            break;
        }
    }
    let (namespace, service) = found.ok_or("no Traefik Service")?;
    let name = service.name_any();
    // Traefik does not log a request to an internal service such as `noop`, so this one comes
    // before the route.
    answers(ctx, namespace, &name, PATH, 404).await?;
    let selector = service
        .spec
        .and_then(|spec| spec.selector)
        .ok_or("Traefik Service has no selector")?;
    let selector = (selector.iter())
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(",");
    let pods = Api::<Pod>::namespaced(ctx.cluster.client().clone(), namespace);
    let line = format!("\"RequestPath\":\"{PATH}\"");
    let end = deadline(60);
    loop {
        for pod in pods.list(&ListParams::default().labels(&selector)).await? {
            let logs = pods.logs(&pod.name_any(), &LogParams::default()).await?;
            if logs
                .lines()
                .any(|l| l.starts_with('{') && l.contains(&line))
            {
                return blocks_only_when_on(ctx, namespace, &name, PATH).await;
            }
        }
        if Instant::now() >= end {
            return Err(format!("no Traefik Pod in {namespace} logged {PATH} as JSON").into());
        }
        sleep(Duration::from_secs(2)).await;
    }
}

/// A banned client gets a 403. It passes while the `neverBlock` input has its address, or with
/// the `block` input off, and the decision stays.
async fn blocks_only_when_on(
    ctx: &mut Context<'_>,
    namespace: &str,
    service: &str,
    path: &str,
) -> Result {
    // A port-forward reaches Traefik from the Pod's own loopback.
    const CLIENT: &str = "127.0.0.1";
    ctx.apply_custom(ROUTE).await?;
    answers(ctx, namespace, service, path, SERVED).await?;
    cscli(ctx, ["cscli", "decisions", "add", "--ip", CLIENT]).await?;
    answers(ctx, namespace, service, path, 403).await?;
    let kind = GroupVersionKind::gvk("traefik.io", "v1alpha1", "Middleware");
    let middlewares = Api::<DynamicObject>::namespaced_with(
        ctx.cluster.client().clone(),
        "crowdsec",
        &ApiResource::from_gvk(&kind),
    );
    for (change, status) in [
        (json!({"clientTrustedIPs": [CLIENT]}), SERVED),
        (json!({"clientTrustedIPs": []}), 403),
        (json!({"enabled": false}), SERVED),
    ] {
        let spec = json!({"spec": {"plugin": {"crowdsec-bouncer": change}}});
        middlewares
            .patch("bouncer", &PatchParams::default(), &Patch::Merge(spec))
            .await?;
        answers(ctx, namespace, service, path, status).await?;
    }
    let decisions = cscli(ctx, ["cscli", "decisions", "list", "--ip", CLIENT]).await?;
    if !decisions.contains(CLIENT) {
        return Err(format!("CrowdSec no longer has the decision: {decisions}").into());
    }
    Ok(())
}

/// Waits for Traefik to answer `path` with `status`. The bouncer reads new decisions every
/// 60 seconds.
async fn answers(
    ctx: &mut Context<'_>,
    namespace: &str,
    service: &str,
    path: &str,
    status: u16,
) -> Result {
    let smoke = std::mem::replace(&mut ctx.namespace, namespace.to_owned());
    let answered = Http {
        service,
        port: 80,
        path,
        post: None,
        status,
        contains: "",
    }
    .check(ctx, 180)
    .await;
    ctx.namespace = smoke;
    answered
}

/// Runs `cscli` in the local API's Pod.
async fn cscli<const N: usize>(ctx: &mut Context<'_>, args: [&str; N]) -> Result<String> {
    let smoke = std::mem::replace(&mut ctx.namespace, "crowdsec".to_owned());
    let output = async {
        let pods = ctx
            .pods()
            .list(&ListParams::default().labels("k8s-app=crowdsec,type=lapi"))
            .await?;
        let pod = pods.items.first().ok_or("CrowdSec has no local API Pod")?;
        ctx.exec(&pod.name_any(), "crowdsec-lapi", args, 30).await
    }
    .await;
    ctx.namespace = smoke;
    output
}

/// Whether the Pod reports the Ready condition.
fn ready(pod: Pod) -> bool {
    pod.status
        .and_then(|status| status.conditions)
        .is_some_and(|conditions| {
            conditions
                .iter()
                .any(|c| c.type_ == "Ready" && c.status == "True")
        })
}

/// Kills the sandbox of an agent Pod, as a node restart does: the Pod keeps its name and its
/// emptyDir, and its init containers run again. The Job completes when an agent runs in a new
/// sandbox on the node.
const RESTART: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: agent-restart, namespace: catalog-smoke}
spec:
  backoffLimit: 0
  activeDeadlineSeconds: 420
  template:
    spec:
      restartPolicy: Never
      hostPID: true
      containers:
        - name: restart
          image: crowdsecurity/crowdsec:v1.8.3@sha256:37c8e8120838a18e1e27e1cd175764018143121972f3934ae801129fcc3c3c42
          securityContext: {privileged: true, runAsUser: 0}
          command:
            - sh
            - -c
            - |
              # The agent's crowdsec process; the LAPI's has no DISABLE_LOCAL_API.
              agent() {
                for p in /proc/[0-9]*; do
                  [ "$(cat $p/comm 2>/dev/null)" = crowdsec ] || continue
                  if tr '\0' '\n' < $p/environ 2>/dev/null | grep -qx DISABLE_LOCAL_API=true; then
                    echo ${p#/proc/}
                    return
                  fi
                done
              }
              until old=$(agent) && [ -n "$old" ]; do sleep 5; done
              net=$(readlink /proc/$old/ns/net)
              for p in /proc/[0-9]*; do
                if [ "$(cat $p/comm 2>/dev/null)" = pause ] && [ "$(readlink $p/ns/net)" = "$net" ]; then
                  echo "killing the sandbox of pid $old"
                  kill -KILL ${p#/proc/}
                fi
              done
              until new=$(agent) && [ -n "$new" ] && [ "$(readlink /proc/$new/ns/net)" != "$net" ]; do sleep 5; done
              echo "agent runs again as pid $new"
"#;
