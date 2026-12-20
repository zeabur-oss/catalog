//! Test data for listmonk.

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
    ctx.until(None, "clusters.postgresql.cnpg.io/listmonk-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Listmonk-ready.
    Http {
        service: "listmonk",
        port: 9000,
        path: "/health",
        post: None,
        status: 200,
        contains: "\"data\":true",
    }
    .check(ctx, 600)
    .await?;
    // Authentication-required.
    Http {
        service: "listmonk",
        port: 9000,
        path: "/api/lists",
        post: None,
        status: 403,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    // Administrator-created.
    ctx.postgres(
        "listmonk-db",
        "listmonk",
        "SELECT count(*) FROM users WHERE username = 'admin' AND status = 'enabled'",
        "1",
        120,
    )
    .await?;
    Ok(())
}
