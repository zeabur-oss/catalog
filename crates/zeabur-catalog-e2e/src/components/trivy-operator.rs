//! Test data for trivy-operator.

use k8s_openapi::api::core::v1::Pod;

use super::ComponentTest;
use crate::checks::{Context, field};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        reinstall: Some(|_| Box::pin(async { Ok(()) })),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.apply::<Pod>(SCANNED).await?;
    // One scan Job runs a container for each image. The operator scans its own images first.
    for container in ["first", "second"] {
        let report = format!("vulnerabilityreport/pod-scanned-{container}");
        ctx.until(None, &report, 900, |o| {
            field(o, "/report/scanner/name", "Trivy")
        })
        .await?;
    }
    Ok(())
}

/// A Pod with two images to scan.
const SCANNED: &str = r#"apiVersion: v1
kind: Pod
metadata: {name: scanned, namespace: catalog-smoke}
spec:
  terminationGracePeriodSeconds: 0
  containers:
    - name: first
      image: registry.k8s.io/e2e-test-images/busybox:1.36.1-1
      command: [sleep, infinity]
    - name: second
      image: registry.k8s.io/e2e-test-images/nginx:1.15-4
"#;
