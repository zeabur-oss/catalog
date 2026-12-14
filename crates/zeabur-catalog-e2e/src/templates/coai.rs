//! Test data for coai.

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
    // Mysql-ready.
    ctx.until(
        None,
        "mysqlclusters.moco.cybozu.com/coai-mysql",
        600,
        |o| condition(o, "Healthy"),
    )
    .await?;
    // Mysql-user-created.
    ctx.ready(None, "job/coai-mysql-app-setup", 600).await?;
    // Api-up.
    Http {
        service: "coai",
        port: 8094,
        path: "/api/",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 60)
    .await?;
    // Default-password-refused.
    Http {
        service: "coai",
        port: 8094,
        path: "/api/login",
        post: Some("{\"username\":\"root\",\"password\":\"chatnio123456\"}"),
        status: 200,
        contains: "invalid username or password",
    }
    .check(ctx, 60)
    .await?;
    // Register-closed.
    Http {
        service: "coai",
        port: 8094,
        path: "/api/register",
        post: Some("{\"username\":\"stranger\",\"password\":\"Stranger-e2e-1234\",\"email\":\"stranger@example.test\"}"),
        status: 200,
        contains: "not open for registration",
    }
    .check(ctx, 60)
    .await?;
    Ok(())
}
