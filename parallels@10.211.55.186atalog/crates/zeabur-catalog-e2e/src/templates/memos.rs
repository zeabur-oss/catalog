//! Test data for memos.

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
    // Memos-ready.
    Http {
        service: "memos",
        port: 5230,
        path: "/healthz",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    // Administrator-created.
    Http {
        service: "memos",
        port: 5230,
        path: "/api/instance/profile",
        post: None,
        status: 200,
        contains: "\"needsSetup\":false",
    }
    .check(ctx, 120)
    .await?;
    Ok(())
}
