//! Test data for dify.

use super::TemplateTest;
use crate::checks::{Context, Http, condition, field};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(store: &S3) -> TemplateTest {
    TemplateTest {
        inputs: [
            ("storageEndpoint".to_owned(), store.endpoint.clone()),
            ("storageRegion".to_owned(), "us-east-1".to_owned()),
            ("storageBucket".to_owned(), store.bucket.clone()),
            ("storageSecret".to_owned(), "e2e-s3".to_owned()),
            ("storageCASecret".to_owned(), "e2e-s3".to_owned()),
            ("storageCAFile".to_owned(), "/storage-ca/ca.crt".to_owned()),
        ]
        .into(),
        s3: true,
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Exercises the installed template.
async fn check(ctx: &Context<'_>) -> Result {
    // Dify-web reads system features from dify-api.
    Http {
        service: "dify-web",
        port: 3000,
        path: "/install",
        post: None,
        status: 200,
        contains: "sso_enforced_for_signin",
    }
    .check(ctx, 900)
    .await?;
    // Database ready.
    ctx.until(None, "clusters.postgresql.cnpg.io/dify-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Queue ready.
    ctx.until(
        None,
        "dragonflies.dragonflydb.io/dify-dragonfly",
        600,
        |o| field(o, "/status/phase", "Ready"),
    )
    .await?;
    // Queue-admin-port-closed.
    ctx.admin_port_closed("dify-api", "dify-dragonfly").await?;
    Ok(())
}
