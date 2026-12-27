//! Test data for victoria-metrics.

use k8s_openapi::api::apps::v1::DaemonSet;
use k8s_openapi::api::core::v1::Secret;
use kube::Api;

use super::ComponentTest;
use super::request_metrics::within;
use crate::checks::{Context, Http, field, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.chart(
        "vm",
        "vmsingles.operator.victoriametrics.com/vm-victoria-metrics-k8s-stack",
    )
    .await?;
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
    let delete = Http {
        service: "vmsingle-vm-victoria-metrics-k8s-stack",
        port: 8428,
        path: "/api/v1/admin/tsdb/delete_series?match%5B%5D=catalog_e2e_nonexistent_series",
        post: Some(""),
        status: 401,
        contains: "",
    };
    for path in [
        delete.path,
        "/api/v1/admin/status/metric_names_stats/reset",
        "/internal/resetRollupResultCache",
    ] {
        within(ctx, "observability", &Http { path, ..delete }, 60).await?;
    }
    let query = Http {
        path: "/api/v1/query?query=1",
        post: None,
        status: 200,
        contains: r#""status":"success""#,
        ..delete
    };
    within(ctx, "observability", &query, 60).await?;

    let secrets = Api::<Secret>::namespaced(ctx.cluster.client().clone(), "observability");
    let key = secrets
        .get("vmsingle-admin-key")
        .await?
        .data
        .and_then(|mut data| data.remove("key"))
        .ok_or("vmsingle-admin-key has no key")?;
    let key = str::from_utf8(&key.0)?;
    let allowed = Http {
        path: &format!("{}&authKey={key}", delete.path),
        status: 204,
        ..delete
    };
    // The HTTP helper includes the request path in errors.
    within(ctx, "observability", &allowed, 60)
        .await
        .map_err(|_with_the_key| {
            "expected HTTP 204 when deleting a missing series with the admin key".into()
        })
}
