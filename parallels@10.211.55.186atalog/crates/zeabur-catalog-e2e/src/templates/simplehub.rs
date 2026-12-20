//! Test data for simplehub.

use super::TemplateTest;
use crate::checks::{Context, Http};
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
    // SimpleHub-ready.
    Http {
        service: "simplehub",
        port: 3000,
        path: "/",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    // Authentication-required.
    Http {
        service: "simplehub",
        port: 3000,
        path: "/api/sites",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 60)
    .await?;
    // Administrator-signs-in.
    let output = ctx
        .exec(
            "simplehub-0",
            "simplehub",
            [
                "node",
                "-e",
                "fetch('http://127.0.0.1:3000/api/auth/login', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({email: process.env.ADMIN_EMAIL, password: process.env.ADMIN_PASSWORD})}).then((r) => r.text()).then(console.log)",
            ],
            60,
        )
        .await?;
    if !output.contains("\"token\"") {
        return Err(format!("the administrator cannot sign in: {output}").into());
    }
    Ok(())
}
