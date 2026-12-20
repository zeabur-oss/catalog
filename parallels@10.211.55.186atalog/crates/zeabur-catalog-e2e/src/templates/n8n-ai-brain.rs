//! Test data for n8n-ai-brain.

use super::TemplateTest;
use crate::checks::{Context, Http, condition};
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
    // Database-ready.
    ctx.until(None, "clusters.postgresql.cnpg.io/n8n-db", 600, |o| {
        condition(o, "Ready")
    })
    .await?;
    ctx.postgres("n8n-db", "n8n", "SELECT 1", "1", 600).await?;
    // N8n-ready.
    Http {
        service: "n8n",
        port: 5678,
        path: "/healthz/readiness",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    Ok(())
}
