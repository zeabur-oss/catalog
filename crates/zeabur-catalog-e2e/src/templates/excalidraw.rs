//! Test data for excalidraw.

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
    // Excalidraw-ready.
    Http {
        service: "excalidraw",
        port: 8080,
        path: "/",
        post: None,
        status: 200,
        contains: "Excalidraw",
    }
    .check(ctx, 300)
    .await?;
    Ok(())
}
