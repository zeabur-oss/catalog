//! Test data for Caddy.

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
    // Caddy-ready.
    Http {
        service: "caddy",
        port: 8080,
        path: "/",
        post: None,
        status: 200,
        contains: "Hello from Caddy deployed on Zeabur OSS!",
    }
    .check(ctx, 180)
    .await?;
    Ok(())
}
