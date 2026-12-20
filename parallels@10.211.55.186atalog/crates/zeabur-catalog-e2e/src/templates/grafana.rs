//! Test data for grafana.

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
    ctx.until(None, "clusters.postgresql.cnpg.io/grafana-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Grafana-ready.
    Http {
        service: "grafana",
        port: 3000,
        path: "/api/health",
        post: None,
        status: 200,
        contains: "\"database\": \"ok\"",
    }
    .check(ctx, 600)
    .await?;
    // Authentication-required.
    Http {
        service: "grafana",
        port: 3000,
        path: "/api/org",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    // Administrator-created.
    ctx.postgres(
        "grafana-db",
        "grafana",
        "SELECT count(*) FROM \"user\" WHERE login = 'admin' AND is_admin",
        "1",
        120,
    )
    .await?;
    Ok(())
}
