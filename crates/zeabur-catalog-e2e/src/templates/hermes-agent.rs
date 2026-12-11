//! Test data for hermes-agent.

use super::TemplateTest;
use crate::checks::{Context, Http};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        inputs: [
            ("model".to_owned(), "e2e-model".to_owned()),
            (
                "adminDomain".to_owned(),
                "admin.hermes-agent.example.test".to_owned(),
            ),
        ]
        .into(),
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Exercises the installed template.
async fn check(ctx: &Context<'_>) -> Result {
    // Hermes-api-ready.
    Http {
        service: "hermes-agent",
        port: 5000,
        path: "/health",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    Ok(())
}
