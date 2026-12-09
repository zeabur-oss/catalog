//! Test data for reloader.

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::ConfigMap;

use super::ComponentTest;
use crate::checks::{Context, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    // Deployment ready.
    ctx.apply::<ConfigMap>(DEPLOYMENT_READY).await?;
    ctx.apply::<Deployment>(DEPLOYMENT_READY_2).await?;
    ctx.ready(Some("catalog-smoke"), "deployment/smoke", 180)
        .await?;
    // Rolls on configmap change. Reloader acts on an update of a ConfigMap it
    // already holds, and treats the first sight of one as an add. Ready does not
    // say its watch has listed the ConfigMap, so a change made too early is
    // missed. Change the ConfigMap again until the pod template shows a reload.
    let mut reloaded = false;
    for revision in 2..=ATTEMPTS + 1 {
        ctx.apply::<ConfigMap>(&config_map(revision)).await?;
        if ctx
            .until(
                Some("catalog-smoke"),
                "deployment/smoke",
                ATTEMPT_SECONDS,
                |o| {
                    typed::<Deployment>(o, |x| {
                        x.spec
                            .and_then(|spec| spec.template.metadata)
                            .and_then(|meta| meta.annotations)
                            .is_some_and(|a| {
                                a.contains_key("reloader.stakater.com/last-reloaded-from")
                            })
                    })
                },
            )
            .await
            .is_ok()
        {
            reloaded = true;
            break;
        }
    }
    if !reloaded {
        return Err("Reloader did not reload the deployment after any ConfigMap change".into());
    }
    ctx.until(Some("catalog-smoke"), "deployment/smoke", 180, |o| {
        typed::<Deployment>(o, |x| x.metadata.generation.is_some_and(|g| g >= 2))
    })
    .await?;
    ctx.ready(Some("catalog-smoke"), "deployment/smoke", 180)
        .await?;
    Ok(())
}

/// How many `ConfigMap` changes to try.
const ATTEMPTS: u32 = 5;
/// How long to wait for a reload after each change.
const ATTEMPT_SECONDS: u64 = 40;

/// The `ConfigMap` with the given revision.
fn config_map(revision: u32) -> String {
    format!(
        "apiVersion: v1\nkind: ConfigMap\nmetadata: {{name: smoke, namespace: catalog-smoke}}\ndata: {{revision: \"{revision}\"}}\n"
    )
}

/// `ConfigMap` applied for deployment-ready.
const DEPLOYMENT_READY: &str = r#"apiVersion: v1
kind: ConfigMap
metadata: {name: smoke, namespace: catalog-smoke}
data: {revision: "1"}
"#;

/// `Deployment` applied for deployment-ready.
const DEPLOYMENT_READY_2: &str = r#"apiVersion: apps/v1
kind: Deployment
metadata:
  name: smoke
  namespace: catalog-smoke
  annotations: {reloader.stakater.com/auto: "true"}
spec:
  selector: {matchLabels: {app: smoke}}
  template:
    metadata: {labels: {app: smoke}}
    spec:
      containers:
        - name: pause
          image: registry.k8s.io/pause:3.10
          envFrom: [{configMapRef: {name: smoke}}]
"#;
