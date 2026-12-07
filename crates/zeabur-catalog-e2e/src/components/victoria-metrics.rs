//! Test data for victoria-metrics.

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
    // Vmsingle operational.
    ctx.all(
        Some("observability"),
        "vmsingles.operator.victoriametrics.com",
        "",
        180,
        |o| field(o, "/status/updateStatus", "operational"),
    )
    .await?;
    Ok(())
}
