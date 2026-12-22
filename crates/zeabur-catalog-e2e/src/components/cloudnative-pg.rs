//! Test data for cloudnative-pg.

use super::ComponentTest;
use crate::checks::{Context, condition, field};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        s3: super::StoreUse::Check,
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    backup_restore(ctx).await?;
    // Catalog rollout start.
    ctx.apply_custom(CATALOG_ROLLOUT_START).await?;
    ctx.apply_custom(CATALOG_ROLLOUT_START_2).await?;
    ctx.until(Some("catalog-smoke"), "cluster/rollout", 600, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Catalog rollout update.
    ctx.apply_custom(CATALOG_ROLLOUT_UPDATE).await?;
    ctx.until(Some("catalog-smoke"), "cluster/rollout", 600, |o| field(o, "/status/image", "ghcr.io/cloudnative-pg/postgresql:18.7-202611230809-standard-trixie@sha256:1abcfd1cac6d53cda5185706819aab36d66a4ed88e99fc2ae44ab0826aa99f00")).await?;
    ctx.until(Some("catalog-smoke"), "cluster/rollout", 600, |o| {
        condition(o, "Ready")
    })
    .await?;
    Ok(())
}

/// Restore from the HTTPS store into a separate cluster and read the original row.
async fn backup_restore(ctx: &mut Context<'_>) -> Result {
    ctx.ready(Some("cnpg-system"), "deployment/plugin-barman-cloud", 180)
        .await?;
    ctx.apply_object(ctx.store.credential_secret()?).await?;
    ctx.apply_custom(&format!(
        r"apiVersion: barmancloud.cnpg.io/v1
kind: ObjectStore
metadata: {{name: smoke, namespace: catalog-smoke}}
spec:
  configuration:
    destinationPath: s3://{}/
    endpointURL: {}
    endpointCA: {{name: e2e-s3, key: ca.crt}}
    s3Credentials:
      accessKeyId: {{name: e2e-s3, key: access-key}}
      secretAccessKey: {{name: e2e-s3, key: secret-key}}
",
        ctx.store.bucket, ctx.store.endpoint
    ))
    .await?;
    ctx.apply_custom(SOURCE).await?;
    ctx.until(None, "clusters.postgresql.cnpg.io/smoke", 600, |o| {
        condition(o, "Ready")
    })
    .await?;
    ctx.exec("smoke-1", "postgres", ["psql", "-X", "-v", "ON_ERROR_STOP=1", "-d", "postgres", "-c",
        "CREATE TABLE marker AS SELECT current_setting('server_version_num')::int / 10000 AS major"], 60).await?;
    ctx.apply_custom(BACKUP).await?;
    ctx.until(None, "backups.postgresql.cnpg.io/smoke", 600, |o| {
        field(o, "/status/phase", "completed")
    })
    .await?;
    ctx.apply_custom(RESTORED).await?;
    ctx.until(None, "clusters.postgresql.cnpg.io/restored", 600, |o| {
        condition(o, "Ready")
    })
    .await?;
    let row = ctx
        .exec(
            "restored-1",
            "postgres",
            [
                "psql",
                "-XAt",
                "-d",
                "postgres",
                "-c",
                "SELECT major, current_setting('server_version_num')::int / 10000 FROM marker",
            ],
            60,
        )
        .await?;
    if row.trim() != "19|19" {
        return Err(
            format!("expected PostgreSQL 19 before and after recovery, got {row:?}").into(),
        );
    }
    Ok(())
}

/// PostgreSQL 19 with WAL archiving through the Barman Cloud plugin.
const SOURCE: &str = r"apiVersion: postgresql.cnpg.io/v1
kind: Cluster
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  instances: 1
  imageCatalogRef:
    apiGroup: postgresql.cnpg.io
    kind: ClusterImageCatalog
    name: postgresql-standard-trixie
    major: 19
  storage: {size: 1Gi}
  plugins:
    - name: barman-cloud.cloudnative-pg.io
      isWALArchiver: true
      parameters: {barmanObjectName: smoke}
";

/// Request a physical backup after committing the marker.
const BACKUP: &str = r"apiVersion: postgresql.cnpg.io/v1
kind: Backup
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  cluster: {name: smoke}
  method: plugin
  pluginConfiguration: {name: barman-cloud.cloudnative-pg.io}
";

/// A fresh data volume with only the archived backup and WAL as input.
const RESTORED: &str = r"apiVersion: postgresql.cnpg.io/v1
kind: Cluster
metadata: {name: restored, namespace: catalog-smoke}
spec:
  instances: 1
  imageCatalogRef:
    apiGroup: postgresql.cnpg.io
    kind: ClusterImageCatalog
    name: postgresql-standard-trixie
    major: 19
  storage: {size: 1Gi}
  bootstrap:
    recovery: {source: original}
  externalClusters:
    - name: original
      plugin:
        name: barman-cloud.cloudnative-pg.io
        parameters: {barmanObjectName: smoke, serverName: smoke}
";

/// `ImageCatalog` applied for catalog-rollout-start.
const CATALOG_ROLLOUT_START: &str = r"apiVersion: postgresql.cnpg.io/v1
kind: ImageCatalog
metadata: {name: rollout, namespace: catalog-smoke}
spec:
  images:
    - major: 18
      image: ghcr.io/cloudnative-pg/postgresql:18.7-202611160820-standard-trixie@sha256:37fdeea29a4d3ed14570f719488ba55bd21e8975eaea864be5ce74d25a9a13de
";

/// `Cluster` applied for catalog-rollout-start.
const CATALOG_ROLLOUT_START_2: &str = r"apiVersion: postgresql.cnpg.io/v1
kind: Cluster
metadata: {name: rollout, namespace: catalog-smoke}
spec:
  instances: 1
  imageCatalogRef:
    apiGroup: postgresql.cnpg.io
    kind: ImageCatalog
    name: rollout
    major: 18
  storage: {size: 1Gi}
";

/// `ImageCatalog` applied for catalog-rollout-update.
const CATALOG_ROLLOUT_UPDATE: &str = r"apiVersion: postgresql.cnpg.io/v1
kind: ImageCatalog
metadata: {name: rollout, namespace: catalog-smoke}
spec:
  images:
    - major: 18
      image: ghcr.io/cloudnative-pg/postgresql:18.7-202611230809-standard-trixie@sha256:1abcfd1cac6d53cda5185706819aab36d66a4ed88e99fc2ae44ab0826aa99f00
";
