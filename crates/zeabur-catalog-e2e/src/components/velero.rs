//! Test data for velero.

use k8s_openapi::api::batch::v1::Job;
use serde_json::json;
use zeabur_catalog_engine::inputs::Settings;
use zeabur_catalog_format::values::Values;

use super::ComponentTest;
use crate::checks::{Context, field};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(store: &S3) -> ComponentTest {
    let configuration = json!({
        // Velero must not restore the test Backup after the check deletes it.
        "backupSyncPeriod": "0s",
        "backupStorageLocation": [{
            "name": "default",
            "annotations": {"helm.sh/resource-policy": "keep"},
            "provider": "aws",
            "default": true,
            "caCertRef": {"name": "velero-ca", "key": "ca.crt"},
            "bucket": store.bucket,
            "config": {
                "region": "us-east-1",
                "s3ForcePathStyle": "true",
                "customerKeyEncryptionSecret": "velero-backup-key/key",
                "s3Url": store.endpoint,
            },
        }],
    });
    let values = Values::from_iter([("configuration".to_owned(), configuration)]);
    let credentials = format!(
        "[default]\naws_access_key_id={}\naws_secret_access_key={}\n",
        store.access_key, store.secret_key,
    );
    ComponentTest {
        settings: Settings {
            releases: [("velero".to_owned(), values)].into(),
            secrets: [
                ("velero/velero-credentials/cloud".to_owned(), credentials),
                ("velero/velero-ca/ca.crt".to_owned(), store.ca.clone()),
            ]
            .into(),
        },
        s3: true,
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    // Velero trusts the test CA and authenticates to S3.
    ctx.until(
        Some("velero"),
        "backupstoragelocations.velero.io/default",
        180,
        |o| field(o, "/status/phase", "Available"),
    )
    .await?;
    // Back up the check namespace.
    ctx.apply_custom(BACKUP).await?;
    ctx.until(Some("velero"), "backups.velero.io/smoke", 180, |o| {
        field(o, "/status/phase", "Completed")
    })
    .await?;
    // The same server and credentials fail without the CA.
    ctx.apply_custom(STORE_WITHOUT_CA).await?;
    ctx.until(
        Some("velero"),
        "backupstoragelocations.velero.io/smoke-without-ca",
        180,
        |o| field(o, "/status/phase", "Unavailable"),
    )
    .await?;
    // The Job reads the backup with the SSE-C key and verifies rejection without it.
    ctx.apply::<Job>(BACKUP_KEY).await?;
    ctx.ready(Some("velero"), "job/smoke-backup-key", 180)
        .await?;
    // A reinstall in the same cluster finds the chart's CRDs and keeps their objects.
    ctx.apply_custom(SCHEDULE).await?;
    let backup = ctx.uid(Some("velero"), "backups.velero.io/smoke").await?;
    let schedule = ctx.uid(Some("velero"), "schedules.velero.io/smoke").await?;
    ctx.reinstall("velero").await?;
    if ctx.uid(Some("velero"), "backups.velero.io/smoke").await? != backup
        || ctx.uid(Some("velero"), "schedules.velero.io/smoke").await? != schedule
    {
        return Err("the reinstall replaced the Backup or the Schedule".into());
    }
    ctx.until(
        Some("velero"),
        "backupstoragelocations.velero.io/default",
        180,
        |o| field(o, "/status/phase", "Available"),
    )
    .await?;
    Ok(())
}

/// `Backup` applied for backup.
const BACKUP: &str = r"apiVersion: velero.io/v1
kind: Backup
metadata: {name: smoke, namespace: velero}
spec:
  includedNamespaces: [catalog-smoke]
  ttl: 1h0m0s
";

/// `Schedule` kept across a reinstall; paused, so it starts no backup.
const SCHEDULE: &str = r"apiVersion: velero.io/v1
kind: Schedule
metadata: {name: smoke, namespace: velero}
spec:
  schedule: '@every 24h'
  paused: true
  template:
    includedNamespaces: [catalog-smoke]
    ttl: 1h0m0s
";

/// `BackupStorageLocation` applied for store-without-ca.
const STORE_WITHOUT_CA: &str = r#"apiVersion: velero.io/v1
kind: BackupStorageLocation
metadata: {name: smoke-without-ca, namespace: velero}
spec:
  provider: aws
  objectStorage: {bucket: e2e}
  config: {region: us-east-1, s3ForcePathStyle: "true", s3Url: "https://s3.catalog-e2e-s3.svc"}
"#;

/// `Job` applied for backup-key.
const BACKUP_KEY: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: smoke-backup-key, namespace: velero}
spec:
  backoffLimit: 0
  template:
    spec:
      restartPolicy: Never
      securityContext:
        runAsNonRoot: true
        runAsUser: 100
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: curl
          image: curlimages/curl:8.24.0@sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c
          securityContext:
            allowPrivilegeEscalation: false
            capabilities: {drop: [ALL]}
          command:
            - sh
            - -euc
            - |
              id=$(sed -n 's/^aws_access_key_id=//p' /credentials/cloud)
              secret=$(sed -n 's/^aws_secret_access_key=//p' /credentials/cloud)
              key=$(cat /backup-key/key)
              md5=$(printf '%s' "$key" | md5sum | cut -c1-32 | sed 's/../\\x&/g')
              get() {
                curl -sS -o /dev/null -w '%{http_code}' --cacert /ca/ca.crt \
                  --aws-sigv4 aws:amz:us-east-1:s3 -u "$id:$secret" "$@" \
                  https://s3.catalog-e2e-s3.svc/e2e/backups/smoke/smoke.tar.gz
              }
              without=$(get)
              with=$(get -H 'x-amz-server-side-encryption-customer-algorithm: AES256' \
                -H "x-amz-server-side-encryption-customer-key: $(printf '%s' "$key" | base64)" \
                -H "x-amz-server-side-encryption-customer-key-MD5: $(printf "$md5" | base64)")
              echo "without the key: $without, with it: $with"
              [ "$without" = 400 ] && [ "$with" = 200 ]
          volumeMounts:
            - {name: credentials, mountPath: /credentials, readOnly: true}
            - {name: ca, mountPath: /ca, readOnly: true}
            - {name: backup-key, mountPath: /backup-key, readOnly: true}
      volumes:
        - {name: credentials, secret: {secretName: velero-credentials}}
        - {name: ca, secret: {secretName: velero-ca}}
        - {name: backup-key, secret: {secretName: velero-backup-key}}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_one_key_per_line() {
        let test = test(&S3::placeholder());
        let credentials = &test.settings.secrets["velero/velero-credentials/cloud"];
        assert!(
            credentials
                .lines()
                .any(|line| line == "aws_access_key_id=e2e")
        );
    }
}
