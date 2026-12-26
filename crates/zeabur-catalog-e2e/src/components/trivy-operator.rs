//! Test data for trivy-operator.

use k8s_openapi::api::core::v1::Pod;
use serde_json::json;
use zeabur_catalog_engine::inputs::Settings;

use super::ComponentTest;
use crate::checks::{Context, field};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        settings: Settings {
            releases: [(
                "trivy-operator".to_owned(),
                // Operator 0.37.0 can drop a queued scan when workloads of several kinds wait.
                json!({"excludeNamespaces": "kube-*,trivy-system,helm-controller,local-path-storage"})
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            )]
            .into(),
            ..Settings::default()
        },
        check: Some(|ctx| Box::pin(check(ctx))),
        reinstall: Some(|_| Box::pin(async { Ok(()) })),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.apply::<Pod>(SCANNED).await?;
    for container in ["large", "small"] {
        let report = format!("vulnerabilityreport/pod-scanned-{container}");
        ctx.until(None, &report, 600, |o| {
            field(o, "/report/scanner/name", "Trivy")
        })
        .await?;
    }
    Ok(())
}

/// A Pod whose first image takes long enough to scan that both scans of its Job overlap.
const SCANNED: &str = r"apiVersion: v1
kind: Pod
metadata: {name: scanned, namespace: catalog-smoke}
spec:
  terminationGracePeriodSeconds: 0
  containers:
    - name: large
      image: mirror.gcr.io/library/nginx:1.21.0
    - name: small
      image: registry.k8s.io/e2e-test-images/busybox:1.36.1-1
      command: [sleep, infinity]
";
