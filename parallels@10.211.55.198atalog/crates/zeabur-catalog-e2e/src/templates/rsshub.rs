//! Test data for rsshub.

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
    // Rsshub-ready.
    Http {
        service: "rsshub",
        port: 1200,
        path: "/",
        post: None,
        status: 200,
        contains: "RSSHub",
    }
    .check(ctx, 300)
    .await?;
    // Authentication-required.
    Http {
        service: "rsshub",
        port: 1200,
        path: "/healthz",
        post: None,
        status: 403,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    Ok(())
}
