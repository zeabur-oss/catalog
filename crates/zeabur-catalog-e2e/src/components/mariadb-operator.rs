//! Test data for mariadb-operator.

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
    // Standalone.
    ctx.apply_custom(STANDALONE_2).await?;
    ctx.until(
        Some("catalog-smoke"),
        "mariadbs.k8s.mariadb.com/smoke",
        600,
        |o| condition(o, "Ready"),
    )
    .await?;
    Ok(())
}

/// `MariaDB` applied for standalone.
const STANDALONE_2: &str = r"apiVersion: k8s.mariadb.com/v1alpha1
kind: MariaDB
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  storage: {size: 1Gi}
  podSecurityContext:
    runAsNonRoot: true
    runAsUser: 999
    runAsGroup: 999
    fsGroup: 999
    seccompProfile: {type: RuntimeDefault}
  securityContext:
    allowPrivilegeEscalation: false
    capabilities: {drop: [ALL]}
";
