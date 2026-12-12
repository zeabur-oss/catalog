//! Test data for code-server.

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
    // Code-server-ready.
    Http {
        service: "code-server",
        port: 8080,
        path: "/healthz",
        post: None,
        status: 200,
        contains: "lastHeartbeat",
    }
    .check(ctx, 300)
    .await?;
    // Authentication-required.
    Http {
        service: "code-server",
        port: 8080,
        path: "/",
        post: None,
        status: 302,
        contains: "login",
    }
    .check(ctx, 120)
    .await?;
    Ok(())
}
