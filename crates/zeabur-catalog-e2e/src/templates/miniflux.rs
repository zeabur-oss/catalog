//! Test data for miniflux.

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
    ctx.until(None, "clusters.postgresql.cnpg.io/miniflux-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Miniflux-ready.
    Http {
        service: "miniflux",
        port: 8080,
        path: "/healthcheck",
        post: None,
        status: 200,
        contains: "OK",
    }
    .check(ctx, 600)
    .await?;
    // Authentication-required.
    Http {
        service: "miniflux",
        port: 8080,
        path: "/v1/me",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    // Administrator-created.
    ctx.postgres(
        "miniflux-db",
        "miniflux",
        "SELECT count(*) FROM users WHERE is_admin",
        "1",
        120,
    )
    .await?;
    Ok(())
}
