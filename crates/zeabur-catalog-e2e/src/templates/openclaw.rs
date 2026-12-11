//! Test data for openclaw.

use super::TemplateTest;
use crate::S3;

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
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
