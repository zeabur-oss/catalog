//! Test data for vaultwarden.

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
    // Vaultwarden-ready.
    Http {
        service: "vaultwarden",
        port: 8080,
        path: "/api/config",
        post: None,
        status: 200,
        contains: "Vaultwarden",
    }
    .check(ctx, 600)
    .await?;
    // Authentication-required.
    Http {
        service: "vaultwarden",
        port: 8080,
        path: "/api/accounts/profile",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    Http {
        service: "vaultwarden",
        port: 8080,
        path: "/admin",
        post: None,
        status: 200,
        contains: "token",
    }
    .check(ctx, 60)
    .await
}
