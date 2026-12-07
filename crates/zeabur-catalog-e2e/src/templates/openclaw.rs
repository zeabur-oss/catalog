//! Test data for openclaw.

use k8s_openapi::api::core::v1::Secret;
use kube::api::DynamicObject;

use super::TemplateTest;
use crate::checks::object;
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        setup: Some(setup),
        inputs: [
            (
                "llmBaseUrl".to_owned(),
                "https://llm.example.test/v1".to_owned(),
            ),
            ("llmModel".to_owned(), "e2e-model".to_owned()),
        ]
        .into(),
        ..TemplateTest::default()
    }
}

/// Makes the objects to apply before the template.
fn setup() -> Result<Vec<DynamicObject>> {
    Ok(vec![object::<Secret>(SETUP)?])
}

/// The Secret applied before the template.
const SETUP: &str = r"apiVersion: v1
kind: Secret
metadata: {name: e2e-provider}
stringData: {api-key: e2e, OPENAI_API_KEY: e2e}
";
