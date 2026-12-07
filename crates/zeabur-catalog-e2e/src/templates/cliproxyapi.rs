//! Test data for cliproxyapi.

use super::TemplateTest;
use crate::checks::{Context, Http};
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
    // Cliproxyapi-ready.
    Http {
        service: "cliproxyapi",
        port: 8317,
        path: "/v1/models",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 300)
    .await?;
    Ok(())
}
