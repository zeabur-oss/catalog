//! Test data for hermes-agent.

use k8s_openapi::api::core::v1::Secret;
use kube::api::DynamicObject;

use super::TemplateTest;
use crate::checks::{Context, Http, object};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        setup: Some(setup),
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

/// Makes the objects to apply before the template.
fn setup() -> Result<Vec<DynamicObject>> {
    Ok(vec![object::<Secret>(SETUP)?])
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

/// The Secret applied before the template.
const SETUP: &str = r"apiVersion: v1
kind: Secret
metadata: {name: e2e-provider}
stringData: {api-key: e2e, OPENAI_API_KEY: e2e}
";
