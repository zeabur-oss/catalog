//! Test data for gitea.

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
    ctx.until(None, "clusters.postgresql.cnpg.io/gitea-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Gitea-ready.
    Http {
        service: "gitea",
        port: 3000,
        path: "/api/healthz",
        post: None,
        status: 200,
        contains: "pass",
    }
    .check(ctx, 900)
    .await?;
    // Authentication-required.
    Http {
        service: "gitea",
        port: 3000,
        path: "/api/v1/user",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    // Administrator-created.
    ctx.postgres(
        "gitea-db",
        "gitea",
        "SELECT count(*) FROM \"user\" WHERE is_admin",
        "1",
        120,
    )
    .await?;
    Ok(())
}
