//! Test data for postgresql.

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
    // Cluster-ready.
    ctx.until(None, "cluster/postgresql", 600, |o| condition(o, "Ready"))
        .await?;
    ctx.postgres("postgresql", "app", "SELECT 1", "1", 600)
        .await?;
    Ok(())
}
