//! Test data for seaweedfs-operator.

use super::ComponentTest;
use crate::checks::Context;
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
    ctx.chart("seaweedfs-operator", "deployment/seaweedfs-operator")
        .await?;
    // One node s3.
    ctx.apply_custom(ONE_NODE_S3_2).await?;
    ctx.ready(Some("catalog-smoke"), "deployment/smoke-s3", 600)
        .await?;
    Ok(())
}

/// `Seaweed` applied for one-node-s3.
const ONE_NODE_S3_2: &str = r"apiVersion: seaweed.seaweedfs.com/v1
kind: Seaweed
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  image: chrislusf/seaweedfs:4.56
  volumeServerDiskCount: 1
  master:
    replicas: 1
    podSecurityContext: &pod
      runAsNonRoot: true
      runAsUser: 1000
      runAsGroup: 1000
      fsGroup: 1000
      seccompProfile: {type: RuntimeDefault}
    containerSecurityContext: &container
      allowPrivilegeEscalation: false
      capabilities: {drop: [ALL]}
  volume:
    replicas: 1
    requests: {storage: 1Gi}
    podSecurityContext: *pod
    containerSecurityContext: *container
  filer:
    replicas: 1
    podSecurityContext: *pod
    containerSecurityContext: *container
  s3:
    replicas: 1
    podSecurityContext: *pod
    containerSecurityContext: *container
";
