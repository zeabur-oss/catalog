//! Test data for local-path-provisioner.

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::PersistentVolumeClaim;
use k8s_openapi::api::storage::v1::StorageClass;
use serde_json::json;
use zeabur_catalog_engine::inputs::Settings;

use super::ComponentTest;
use crate::checks::{Context, bound, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        settings: Settings {
            releases: [
                // K3s, RKE2 and KubeSolo have their own local-path class.
                (
                    "local-path-provisioner".to_owned(),
                    json!({"storageClass": {"name": "local-path-catalog"}})
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                ),
            ]
            .into(),
            secrets: std::collections::BTreeMap::new(),
        },
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    // Provision.
    ctx.apply::<PersistentVolumeClaim>(PROVISION).await?;
    ctx.apply::<Deployment>(PROVISION_2).await?;
    ctx.until(
        Some("catalog-smoke"),
        "PersistentVolumeClaim/smoke",
        180,
        bound,
    )
    .await?;
    ctx.ready(Some("catalog-smoke"), "deployment/smoke", 180)
        .await?;
    ctx.until(None, "storageclass/local-path-catalog", 180, |o| {
        typed::<StorageClass>(o, |x| {
            x.volume_binding_mode.as_deref() == Some("WaitForFirstConsumer")
        })
    })
    .await?;
    Ok(())
}

/// `PersistentVolumeClaim` applied for provision.
const PROVISION: &str = r"apiVersion: v1
kind: PersistentVolumeClaim
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  accessModes: [ReadWriteOnce]
  storageClassName: local-path-catalog
  resources:
    requests: {storage: 1Gi}
";

/// `Deployment` applied for provision.
const PROVISION_2: &str = r"apiVersion: apps/v1
kind: Deployment
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  selector: {matchLabels: {app: smoke}}
  template:
    metadata: {labels: {app: smoke}}
    spec:
      containers:
        - name: pause
          image: registry.k8s.io/pause:3.10
          volumeMounts: [{name: data, mountPath: /data}]
      volumes:
        - name: data
          persistentVolumeClaim: {claimName: smoke}
";
