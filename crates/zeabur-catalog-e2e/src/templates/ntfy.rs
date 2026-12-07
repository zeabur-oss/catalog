//! Test data for ntfy.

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
    // Ntfy-ready.
    Http {
        service: "ntfy",
        port: 8080,
        path: "/v1/health",
        post: None,
        status: 200,
        contains: "\"healthy\":true",
    }
    .check(ctx, 600)
    .await?;
    // Anonymous-access-denied.
    Http {
        service: "ntfy",
        port: 8080,
        path: "/test/json?poll=1",
        post: None,
        status: 403,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    Ok(())
}
