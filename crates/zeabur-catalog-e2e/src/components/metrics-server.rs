//! Test data for metrics-server.

use k8s_openapi::api::apps::v1::Deployment;
use kube::api::{Patch, PatchParams};
use kube::{Api, ResourceExt as _};
use serde_json::json;
use zeabur_catalog_engine::inputs::{Settings, Values};
use zeabur_catalog_engine::objects::{
    CHART_NAMESPACE, HelmChart, HelmChartConfig, MANAGED_BY, MANAGED_BY_ZEABUR,
};
use zeabur_catalog_format::component::Release;
use zeabur_catalog_kube::{Run, install};

use super::ComponentTest;
use crate::checks::{Context, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        settings: Settings {
            releases: [
                // kind's kubelets serve self-signed certificates.
                (
                    "metrics-server".to_owned(),
                    json!({"args": ["--metric-resolution=15s", "--kubelet-insecure-tls"]})
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                ),
            ]
            .into(),
            secrets: std::collections::BTreeMap::new(),
        },
        ..ComponentTest::default()
    }
}

/// Exercise an upgrade in smoke. Measurements use an unmodified catalog.
pub(crate) async fn upgrade(ctx: &Context<'_>, run: &Run<'_>) -> Result {
    const ID: &str = "metrics-server";
    let cluster = ctx.cluster;
    let mut old = run.snapshot.clone();
    old.index.catalog.version = "0.8.0".into();
    old.components.insert(
        ID.into(),
        serde_json::from_str(include_str!(
            "../../../zeabur-catalog-engine/tests/v0.8.0/metrics-server.json"
        ))?,
    );
    install(
        cluster,
        &Run {
            snapshot: &old,
            ..*run
        },
        ID,
    )
    .await?;

    let charts = Api::<HelmChart>::namespaced(cluster.client().clone(), CHART_NAMESPACE);
    let configs = Api::<HelmChartConfig>::namespaced(cluster.client().clone(), CHART_NAMESPACE);
    let before = charts.get(ID).await?;
    let edit = json!({"spec":{"values":{"resources":{"requests":{"cpu":"30m"}}}}});
    let edited = configs
        .patch(ID, &PatchParams::default(), &Patch::Merge(edit))
        .await?;

    // Change an unset default even when the checkout still ships the released chart.
    let mut next = run.snapshot.clone();
    next.index.catalog.version = "0.8.1".into();
    let file = next
        .components
        .get_mut(ID)
        .ok_or("missing metrics-server")?;
    let chart = file
        .declaration
        .releases
        .iter_mut()
        .find_map(|r| match r {
            Release::Helm(chart) => Some(chart),
            Release::Inline(_) | Release::Manifest(_) | Release::Unknown => None,
        })
        .ok_or("missing metrics-server chart")?;
    zeabur_catalog_format::values::merge(
        &mut chart.values,
        serde_json::from_value(json!({"resources":{"requests":{"memory":"48Mi"}}}))?,
    );
    let upgrade = Run {
        snapshot: &next,
        given: &Values::new(),
        ..*run
    };
    install(cluster, &upgrade, ID).await?;
    let after = charts.get(ID).await?;
    let config = configs.get(ID).await?;
    if before.metadata.uid != after.metadata.uid
        || before.metadata.labels != after.metadata.labels
        || after.labels().get(MANAGED_BY).map(String::as_str) != Some(MANAGED_BY_ZEABUR)
        || config.metadata.labels != edited.metadata.labels
        || before.spec == after.spec
        || config.metadata.uid != edited.metadata.uid
        || config.spec != edited.spec
    {
        return Err(
            "upgrade changed ownership or settings, or skipped the new chart values".into(),
        );
    }
    ctx.until(
        Some(CHART_NAMESPACE),
        "deployment/metrics-server",
        180,
        |object| {
            typed::<Deployment>(object, |deployment| {
                let Some(pod) = deployment.spec.and_then(|d| d.template.spec) else {
                    return false;
                };
                pod.containers.iter().any(|c| {
                    let Some(requests) = c.resources.as_ref().and_then(|r| r.requests.as_ref())
                    else {
                        return false;
                    };
                    c.name == ID
                        && requests.get("cpu").is_some_and(|v| v.0 == "30m")
                        && requests.get("memory").is_some_and(|v| v.0 == "48Mi")
                        && c.args
                            .iter()
                            .flatten()
                            .any(|a| a == "--kubelet-insecure-tls")
                })
            })
        },
    )
    .await?;
    install(cluster, &upgrade, ID).await?;
    if charts.get(ID).await?.metadata.generation != after.metadata.generation
        || configs.get(ID).await?.metadata.generation != config.metadata.generation
    {
        return Err("a second install changed the chart or settings".into());
    }
    Ok(())
}
