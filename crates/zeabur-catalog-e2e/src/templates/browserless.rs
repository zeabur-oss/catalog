//! Test data for browserless.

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
    // Authentication-required.
    Http {
        service: "browserless",
        port: 3000,
        path: "/pressure",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 300)
    .await?;
    Ok(())
}
