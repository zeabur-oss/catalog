//! Test data for seaweedfs.

use super::TemplateTest;
use crate::checks::{Context, Http, condition};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Exercises the installed template.
async fn check(ctx: &Context<'_>) -> Result {
    // Seaweed-ready.
    ctx.until(None, "seaweeds.seaweed.seaweedfs.com/files", 600, |o| {
        condition(o, "Ready")
    })
    .await?;
    // S3-ready.
    ctx.ready(None, "deployment/files-s3", 300).await?;
    // S3-requires-a-key.
    Http {
        service: "files-s3",
        port: 8333,
        path: "/",
        post: None,
        status: 403,
        contains: "AccessDenied",
    }
    .check(ctx, 60)
    .await?;
    Ok(())
}
