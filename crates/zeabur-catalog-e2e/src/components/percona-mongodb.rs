//! Test data for percona-mongodb.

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
    // One member replset.
    ctx.apply_custom(ONE_MEMBER_REPLSET).await?;
    ctx.until(
        Some("catalog-smoke"),
        "perconaservermongodbs.psmdb.percona.com/smoke",
        600,
        |o| field(o, "/status/state", "ready"),
    )
    .await?;
    Ok(())
}

/// `PerconaServerMongoDB` applied for one-member-replset.
const ONE_MEMBER_REPLSET: &str = r"apiVersion: psmdb.percona.com/v1
kind: PerconaServerMongoDB
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  crVersion: 1.23.1
  # MongoDB 8 does not start on Linux 6.19 and newer (SERVER-121912); 7.0 runs everywhere.
  image: percona/percona-server-mongodb:7.0.43-23
  unsafeFlags: {replsetSize: true}
  replsets:
    - name: rs0
      size: 1
      volumeSpec:
        persistentVolumeClaim:
          resources: {requests: {storage: 1Gi}}
  sharding: {enabled: false}
";
