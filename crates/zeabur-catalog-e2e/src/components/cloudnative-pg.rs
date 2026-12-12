//! Test data for cloudnative-pg.

use super::ComponentTest;
use crate::checks::{Context, condition, field};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    // One instance cluster.
    ctx.apply_custom(ONE_INSTANCE_CLUSTER).await?;
    ctx.until(
        Some("catalog-smoke"),
        "clusters.postgresql.cnpg.io/smoke",
        600,
        |o| condition(o, "Ready"),
    )
    .await?;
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
    // Object store.
    ctx.apply_custom(OBJECT_STORE).await?;
    ctx.ready(Some("cnpg-system"), "deployment/plugin-barman-cloud", 180)
        .await?;
    Ok(())
}

/// `Cluster` applied for one-instance-cluster.
const ONE_INSTANCE_CLUSTER: &str = r"apiVersion: postgresql.cnpg.io/v1
kind: Cluster
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  instances: 1
  imageCatalogRef:
    apiGroup: postgresql.cnpg.io
    kind: ClusterImageCatalog
    name: postgresql-standard-trixie
    major: 18
  storage: {size: 1Gi}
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
      image: ghcr.io/cloudnative-pg/postgresql:19.0-202611230809-standard-trixie@sha256:6f17393bf934a41fec47439306a17e087c5c2f419ddd5bf4b8dc0241da4bceb0
";

/// `ObjectStore` applied for object-store.
const OBJECT_STORE: &str = r"apiVersion: barmancloud.cnpg.io/v1
kind: ObjectStore
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  retentionPolicy: 7d
  configuration:
    destinationPath: s3://smoke/
    endpointURL: http://s3.invalid:9000
    s3Credentials:
      accessKeyId: {name: smoke-s3, key: ACCESS_KEY_ID}
      secretAccessKey: {name: smoke-s3, key: ACCESS_SECRET_KEY}
";
