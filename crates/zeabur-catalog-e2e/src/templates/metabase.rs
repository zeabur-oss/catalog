//! Test data for metabase.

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
    ctx.until(None, "clusters.postgresql.cnpg.io/metabase-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Metabase-ready.
    Http {
        service: "metabase",
        port: 3000,
        path: "/api/health",
        post: None,
        status: 200,
        contains: "\"ok\"",
    }
    .check(ctx, 900)
    .await?;
    // Administrator-created.
    Http {
        service: "metabase",
        port: 3000,
        path: "/api/session/properties",
        post: None,
        status: 200,
        contains: "\"has-user-setup\":true",
    }
    .check(ctx, 300)
    .await?;
    // Authentication-required.
    Http {
        service: "metabase",
        port: 3000,
        path: "/api/user/current",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    Ok(())
}
