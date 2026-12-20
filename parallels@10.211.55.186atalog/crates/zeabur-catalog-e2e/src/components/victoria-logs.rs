//! Test data for victoria-logs.

use super::ComponentTest;
use crate::checks::{Context, field};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &Context<'_>) -> Result {
    // Operational.
    ctx.until(
        Some("observability"),
        "vlsingles.operator.victoriametrics.com/victoria-logs",
        180,
        |o| field(o, "/status/updateStatus", "operational"),
    )
    .await?;
    ctx.until(
        Some("observability"),
        "vlagents.operator.victoriametrics.com/collector",
        180,
        |o| field(o, "/status/updateStatus", "operational"),
    )
    .await?;
    Ok(())
}
