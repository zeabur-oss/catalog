//! Test data for moco.

use super::ComponentTest;
use crate::checks::{Context, condition};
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
        "mysqlclusters.moco.cybozu.com/smoke",
        600,
        |o| condition(o, "Healthy"),
    )
    .await?;
    Ok(())
}

/// `MySQLCluster` applied for one-instance.
const ONE_INSTANCE_2: &str = r"apiVersion: moco.cybozu.com/v1beta2
kind: MySQLCluster
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  replicas: 1
  podTemplate:
    spec:
      securityContext:
        runAsNonRoot: true
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: mysqld
          image: ghcr.io/cybozu-go/moco/mysql:8.4.10.1
          securityContext:
            runAsUser: 10000
            runAsGroup: 10000
            allowPrivilegeEscalation: false
            capabilities: {drop: [ALL]}
    overwriteContainers:
      - name: agent
        securityContext: &system
          runAsUser: 10000
          runAsGroup: 10000
          allowPrivilegeEscalation: false
          capabilities: {drop: [ALL]}
      - name: moco-init
        securityContext: *system
      - name: copy-moco-init
        securityContext: *system
      - name: slow-log
        securityContext: *system
  volumeClaimTemplates:
    - metadata: {name: mysql-data}
      spec:
        accessModes: [ReadWriteOnce]
        resources: {requests: {storage: 1Gi}}
";
