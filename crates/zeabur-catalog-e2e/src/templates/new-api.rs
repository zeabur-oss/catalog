//! Test data for new-api.

use super::TemplateTest;
use crate::checks::{Context, condition};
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
    // Database-ready.
    ctx.until(None, "clusters.postgresql.cnpg.io/newapi-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    Ok(())
}
