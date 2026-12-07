//! Test data for mattermost.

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
    ctx.until(
        None,
        "clusters.postgresql.cnpg.io/mattermost-db",
        900,
        |o| condition(o, "Ready"),
    )
    .await?;
    // Mattermost-ready.
    Http {
        service: "mattermost",
        port: 8065,
        path: "/api/v4/system/ping",
        post: None,
        status: 200,
        contains: "\"status\":\"OK\"",
    }
    .check(ctx, 900)
    .await?;
    // Authentication-required.
    Http {
        service: "mattermost",
        port: 8065,
        path: "/api/v4/users/me",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    // Sign-up-refused.
    Http { service: "mattermost", port: 8065, path: "/api/v4/users", post: Some("{\"username\":\"stranger\",\"email\":\"stranger@example.test\",\"password\":\"Stranger-e2e-password-1234\"}"), status: 403, contains: "" }.check(ctx, 60).await?;
    // Administrator-created.
    ctx.postgres(
        "mattermost-db",
        "mattermost",
        "SELECT count(*) FROM users WHERE username = 'admin' AND roles LIKE '%system_admin%'",
        "1",
        120,
    )
    .await?;
    Ok(())
}
