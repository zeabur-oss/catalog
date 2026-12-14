//! Test data for langbot.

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
    // LangBot-ready.
    Http {
        service: "langbot",
        port: 5300,
        path: "/healthz",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    // Administrator-created.
    Http {
        service: "langbot",
        port: 5300,
        path: "/api/v1/user/init",
        post: None,
        status: 200,
        contains: "\"initialized\":true",
    }
    .check(ctx, 600)
    .await?;
    Ok(())
}
