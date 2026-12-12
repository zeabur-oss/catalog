//! Test data for dragonfly-operator.

use k8s_openapi::api::apps::v1::StatefulSet;

use super::ComponentTest;
use crate::checks::{Context, field, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        security: "restricted",
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    // One instance.
    ctx.apply_custom(ONE_INSTANCE_2).await?;
    ctx.until(
        Some("catalog-smoke"),
        "dragonflies.dragonflydb.io/smoke",
        600,
        |o| field(o, "/status/phase", "Ready"),
    )
    .await?;
    ctx.until(None, "statefulset/smoke", 600, |o| {
        typed::<StatefulSet>(o, |set| {
            set.spec
                .and_then(|spec| spec.template.spec)
                .and_then(|spec| spec.containers.into_iter().next())
                .and_then(|container| container.image)
                .as_deref()
                == Some(DEFAULT_IMAGE)
        })
    })
    .await?;
    Ok(())
}

/// Image the operator uses when the resource leaves it out.
const DEFAULT_IMAGE: &str = "docker.dragonflydb.io/dragonflydb/dragonfly:v2.2.0@sha256:563b19c32763003629516770f6123fbd04b18eaa4946d24f51394a9239652dfa";

/// `Dragonfly` applied for one-instance.
const ONE_INSTANCE_2: &str = r#"apiVersion: dragonflydb.io/v1alpha1
kind: Dragonfly
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  replicas: 1
  args: ["--proactor_threads=1"]
  resources:
    requests: {cpu: 50m, memory: 256Mi}
    limits: {memory: 512Mi}
  podSecurityContext:
    runAsNonRoot: true
    runAsUser: 999
    runAsGroup: 999
    fsGroup: 999
    seccompProfile: {type: RuntimeDefault}
  containerSecurityContext:
    allowPrivilegeEscalation: false
    capabilities: {drop: [ALL]}
"#;
