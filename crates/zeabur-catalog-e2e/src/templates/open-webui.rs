//! Test data for open-webui.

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
    // Open-webui-ready.
    Http {
        service: "open-webui",
        port: 8080,
        path: "/health",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    // Pipeline-ready.
    Http {
        service: "pipeline",
        port: 9099,
        path: "/",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    Ok(())
}
