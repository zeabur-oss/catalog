//! Test data for error-pages.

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
    // Pages.
    Http {
        service: "error-pages",
        port: 8080,
        path: "/502.html",
        post: None,
        status: 200,
        contains: "Bad gateway",
    }
    .check(ctx, 180)
    .await?;
    // Maintenance-port.
    Http {
        service: "error-pages",
        port: 8081,
        path: "/any/path",
        post: None,
        status: 503,
        contains: "Down for maintenance",
    }
    .check(ctx, 60)
    .await?;
    Ok(())
}
