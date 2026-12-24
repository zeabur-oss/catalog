//! Test data for paperless-ngx.

use super::TemplateTest;
use crate::checks::{Context, Http, condition, field};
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
        "clusters.postgresql.cnpg.io/paperless-ngx-db",
        900,
        |o| condition(o, "Ready"),
    )
    .await?;
    // Queue-ready.
    ctx.until(
        None,
        "dragonflies.dragonflydb.io/paperless-ngx-dragonfly",
        600,
        |o| field(o, "/status/phase", "Ready"),
    )
    .await?;
    // Paperless-ngx-ready.
    Http {
        service: "paperless-ngx",
        port: 8000,
        path: "/accounts/login/",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 900)
    .await?;
    // Authentication-required.
    Http {
        service: "paperless-ngx",
        port: 8000,
        path: "/api/documents/",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    // Administrator-created.
    ctx.postgres(
        "paperless-ngx-db",
        "paperless",
        "SELECT count(*) FROM auth_user WHERE username = 'admin' AND is_superuser",
        "1",
        120,
    )
    .await?;
    // Queue-admin-port-closed.
    ctx.admin_port_closed("paperless-ngx", "paperless-ngx-dragonfly")
        .await?;
    Ok(())
}
