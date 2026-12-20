//! Test data for anythingllm.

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
    // Anythingllm-ready.
    Http {
        service: "anythingllm",
        port: 3001,
        path: "/api/ping",
        post: None,
        status: 200,
        contains: "\"online\":true",
    }
    .check(ctx, 900)
    .await?;
    // Authentication-required.
    Http {
        service: "anythingllm",
        port: 3001,
        path: "/api/system/check-token",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    Ok(())
}
