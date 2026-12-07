//! Test data for meilisearch.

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
    // Meilisearch-ready.
    Http {
        service: "meilisearch",
        port: 7700,
        path: "/health",
        post: None,
        status: 200,
        contains: "available",
    }
    .check(ctx, 600)
    .await?;
    // Master-key-required.
    Http {
        service: "meilisearch",
        port: 7700,
        path: "/keys",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    Ok(())
}
