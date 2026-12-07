//! Test data for umami.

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
    ctx.until(None, "clusters.postgresql.cnpg.io/umami-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Umami-ready.
    Http {
        service: "umami",
        port: 3000,
        path: "/api/heartbeat",
        post: None,
        status: 200,
        contains: "\"ok\":true",
    }
    .check(ctx, 600)
    .await?;
    // Authentication-required.
    Http {
        service: "umami",
        port: 3000,
        path: "/api/websites",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    // Default-password-replaced.
    ctx.postgres(
        "umami-db",
        "umami",
        "SELECT count(*) FROM \"user\" WHERE username = 'admin' AND password LIKE '$2a$%'",
        "1",
        120,
    )
    .await?;
    Ok(())
}
