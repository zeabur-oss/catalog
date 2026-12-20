//! Test data for victoria-metrics.

use k8s_openapi::api::apps::v1::DaemonSet;

use super::ComponentTest;
use crate::checks::{Context, field, typed};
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
    // A repeated singleton flag makes node-exporter exit, so the DaemonSet never becomes ready.
    ctx.all(
        Some("observability"),
        "daemonset",
        "app.kubernetes.io/name=prometheus-node-exporter",
        180,
        |o| {
            typed::<DaemonSet>(o, |set| {
                let status = set.status.unwrap_or_default();
                status.desired_number_scheduled > 0
                    && status.number_ready == status.desired_number_scheduled
            })
        },
    )
    .await?;
    Ok(())
}
