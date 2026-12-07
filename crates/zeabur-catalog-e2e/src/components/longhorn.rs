//! Test data for longhorn.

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
                // The chart requires confirmation before removal.
                (
                    "longhorn".to_owned(),
                    json!({"defaultSettings": {"deletingConfirmationFlag": true}})
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                ),
            ]
            .into(),
            secrets: std::collections::BTreeMap::new(),
        },
        // Longhorn uses iSCSI. kind nodes lack an initiator.
        node_setup: Some(
            "apt-get update -qq && apt-get install -y -qq open-iscsi nfs-common && systemctl enable --now iscsid",
        ),
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    // Driver.
    ctx.ready(
        Some("longhorn-system"),
        "deployment/longhorn-driver-deployer",
        180,
    )
    .await?;
    // Provision.
    ctx.apply::<PersistentVolumeClaim>(PROVISION).await?;
    ctx.until(
        Some("catalog-smoke"),
        "PersistentVolumeClaim/smoke",
        600,
        bound,
    )
    .await?;
    ctx.until(None, "storageclass/longhorn", 600, |o| {
        typed::<StorageClass>(o, |x| x.allow_volume_expansion == Some(true))
    })
    .await?;
    ctx.until(None, "storageclass/longhorn", 600, |o| {
        typed::<StorageClass>(o, |x| {
            x.parameters
                .and_then(|mut parameters| parameters.remove("numberOfReplicas"))
                .as_deref()
                == Some("0")
        })
    })
    .await?;
    // Local class.
    ctx.apply::<PersistentVolumeClaim>(LOCAL_CLASS).await?;
    ctx.until(None, "storageclass/longhorn-local", 600, |o| {
        typed::<StorageClass>(o, |x| {
            x.parameters
                .and_then(|mut parameters| parameters.remove("numberOfReplicas"))
                .as_deref()
                == Some("1")
        })
    })
    .await?;
    ctx.until(None, "storageclass/longhorn-local", 600, |o| {
        typed::<StorageClass>(o, |x| {
            x.parameters
                .and_then(|mut parameters| parameters.remove("dataLocality"))
                .as_deref()
                == Some("strict-local")
        })
    })
    .await?;
    ctx.until(None, "storageclass/longhorn-local", 600, |o| {
        typed::<StorageClass>(o, |x| {
            x.parameters
                .and_then(|mut parameters| parameters.remove("fsType"))
                .as_deref()
                == Some("ext4")
        })
    })
    .await?;
    ctx.until(None, "storageclass/longhorn-local", 600, |o| {
        typed::<StorageClass>(o, |x| x.reclaim_policy.as_deref() == Some("Delete"))
    })
    .await?;
    ctx.until(
        Some("catalog-smoke"),
        "PersistentVolumeClaim/smoke-local",
        600,
        bound,
    )
    .await?;
    Ok(())
}

/// `PersistentVolumeClaim` applied for provision.
const PROVISION: &str = r"apiVersion: v1
kind: PersistentVolumeClaim
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  accessModes: [ReadWriteOnce]
  storageClassName: longhorn
  resources:
    requests: {storage: 1Gi}
";

/// `PersistentVolumeClaim` applied for local-class.
const LOCAL_CLASS: &str = r"apiVersion: v1
kind: PersistentVolumeClaim
metadata: {name: smoke-local, namespace: catalog-smoke}
spec:
  accessModes: [ReadWriteOnce]
  storageClassName: longhorn-local
  resources:
    requests: {storage: 1Gi}
";
