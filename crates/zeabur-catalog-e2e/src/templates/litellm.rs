//! Test data for litellm.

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
    // Postgresql-ready.
    ctx.until(None, "clusters.postgresql.cnpg.io/litellm-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Litellm-ready.
    Http {
        service: "litellm",
        port: 4000,
        path: "/health/readiness",
        post: None,
        status: 200,
        contains: "connected",
    }
    .check(ctx, 900)
    .await?;
    // Authentication-required.
    Http {
        service: "litellm",
        port: 4000,
        path: "/key/list",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    // Migrations-applied.
    ctx.postgres(
        "litellm-db",
        "litellm",
        "SELECT count(*) > 0 FROM _prisma_migrations WHERE finished_at IS NOT NULL",
        "t",
        120,
    )
    .await?;
    Ok(())
}
