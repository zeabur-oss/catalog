//! Back up a stopped service and restore its files to a new disk.

use k8s_openapi::api::apps::v1::StatefulSet;
use k8s_openapi::api::core::v1::{PersistentVolumeClaim, Pod};
use kube::runtime::wait::await_condition;
use serde_json::json;
use tokio::time::timeout_at;
use zeabur_catalog_engine::steps::dynamic;

use super::ComponentTest;
use crate::checks::{Context, condition, deadline};
use crate::{Result, S3};

pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        s3: true,
        // A Backup in the test namespace would block removal.
        reinstall: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.apply::<PersistentVolumeClaim>(SOURCE).await?;
    let mut service: StatefulSet = serde_saphyr::from_str(SERVICE)?;
    ctx.apply_object(dynamic(&service)?).await?;
    ctx.ready(None, "statefulset/writer", 180).await?;
    let original = ctx
        .exec(
            "writer-0",
            "files",
            [
                "sh",
                "-ec",
                "cat /proc/sys/kernel/random/uuid > /disk/marker && cat /disk/marker",
            ],
            60,
        )
        .await?;
    if original.is_empty() {
        return Err("the writer produced an empty marker".into());
    }
    service.spec.as_mut().ok_or("writer has no spec")?.replicas = Some(0);
    ctx.apply_object(dynamic(&service)?).await?;
    // The StatefulSet can report zero while the Pod still holds the disk.
    timeout_at(
        deadline(180),
        await_condition(ctx.pods(), "writer-0", |pod: Option<&Pod>| pod.is_none()),
    )
    .await
    .map_err(|_elapsed| "writer-0 did not stop before backup")??;

    ctx.apply_object(ctx.store.credential_secret()?).await?;
    ctx.apply_object(dynamic(&crate::s3::secret(
        "restic",
        [("password", crate::s3::token::<20>()?)],
    ))?)
    .await?;
    let backend = json!({
        "repoPasswordSecretRef": {"name": "restic", "key": "password"},
        "s3": {
            "endpoint": ctx.store.endpoint, "bucket": ctx.store.bucket,
            "accessKeyIDSecretRef": {"name": "e2e-s3", "key": "access-key"},
            "secretAccessKeySecretRef": {"name": "e2e-s3", "key": "secret-key"}
        },
        "tlsOptions": {"caCert": "/mnt/backup-ca/ca.crt"},
        "volumeMounts": [{"name": "backup-ca", "mountPath": "/mnt/backup-ca"}]
    });
    let volumes = json!([{
        "name": "backup-ca",
        "secret": {"secretName": "e2e-s3", "items": [{"key": "ca.crt", "path": "ca.crt"}]}
    }]);
    ctx.apply_object(serde_json::from_value(json!({
        "apiVersion": "k8up.io/v1", "kind": "Backup", "metadata": {"name": "stopped"},
        "spec": {"backend": backend, "volumes": volumes}
    }))?)
    .await?;
    ctx.until(None, "backups.k8up.io/stopped", 300, |o| {
        condition(o, "Completed")
    })
    .await?;

    ctx.apply::<PersistentVolumeClaim>(TARGET).await?;
    ctx.apply_object(serde_json::from_value(json!({
        "apiVersion": "k8up.io/v1", "kind": "Restore", "metadata": {"name": "files"},
        "spec": {
            "backend": backend, "volumes": volumes,
            "restoreMethod": {"folder": {"claimName": "restored"}}
        }
    }))?)
    .await?;
    ctx.until(None, "restores.k8up.io/files", 300, |o| {
        condition(o, "Completed")
    })
    .await?;
    ctx.apply::<Pod>(READER).await?;
    ctx.ready(None, "pod/reader", 180).await?;
    let restored = ctx
        .exec(
            "reader",
            "files",
            [
                "find", "/disk", "-type", "f", "-name", "marker", "-exec", "cat", "{}", ";",
            ],
            60,
        )
        .await?;
    if restored != original {
        return Err(format!(
            "restored marker on the stopped service's ReadWriteOnce disk: expected {original:?}, got {restored:?}"
        ).into());
    }
    Ok(())
}

const SOURCE: &str = r#"apiVersion: v1
kind: PersistentVolumeClaim
metadata:
  name: data
  annotations: {k8up.io/backup: "true"}
spec:
  accessModes: [ReadWriteOnce]
  resources: {requests: {storage: 1Gi}}
"#;

const SERVICE: &str = r#"apiVersion: apps/v1
kind: StatefulSet
metadata: {name: writer}
spec:
  serviceName: writer
  replicas: 1
  selector: {matchLabels: {app: writer}}
  template:
    metadata: {labels: {app: writer}}
    spec:
      terminationGracePeriodSeconds: 1
      containers:
        - name: files
          image: docker.io/library/busybox:1.38.0@sha256:a46257e06c82ad85242d0d38077d0a52d9896389ca60a1a59d3463db586e5fa4
          command: [sleep, "3600"]
          volumeMounts: [{name: disk, mountPath: /disk}]
      volumes:
        - name: disk
          persistentVolumeClaim: {claimName: data}
"#;

const TARGET: &str = r"apiVersion: v1
kind: PersistentVolumeClaim
metadata: {name: restored}
spec:
  accessModes: [ReadWriteOnce]
  resources: {requests: {storage: 1Gi}}
";

const READER: &str = r#"apiVersion: v1
kind: Pod
metadata: {name: reader}
spec:
  terminationGracePeriodSeconds: 1
  containers:
    - name: files
      image: docker.io/library/busybox:1.38.0@sha256:a46257e06c82ad85242d0d38077d0a52d9896389ca60a1a59d3463db586e5fa4
      command: [sleep, "3600"]
      volumeMounts: [{name: disk, mountPath: /disk, readOnly: true}]
  volumes:
    - name: disk
      persistentVolumeClaim: {claimName: restored}
"#;
