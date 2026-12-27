//! Test data for reloader.

use std::process::Command;
use std::time::Duration;

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::{ConfigMap, Secret};
use kube::Api;
use kube::api::ListParams;
use tokio::time::{sleep, timeout};
use zeabur_catalog_engine::plan::PlanError;
use zeabur_catalog_format::component::Release;
use zeabur_catalog_kube::{KubeCluster, Run, RunError, install};

use super::ComponentTest;
use crate::checks::{Context, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Leave the name free for the trial's normal install.
pub(crate) async fn clear_history(cluster: &KubeCluster, run: &Run<'_>, id: &str) -> Result {
    let chart = run
        .snapshot
        .components
        .get(id)
        .and_then(|file| file.declaration.release(id))
        .and_then(Release::helm)
        .ok_or("missing Reloader chart")?;
    let name = chart.helm_name();
    let ns = chart.namespace.as_str();
    helm(&[
        "install",
        name,
        &chart.chart,
        "--repo",
        chart.repo.as_deref().ok_or("missing Reloader repository")?,
        "--version",
        &chart.version,
        "-n",
        ns,
        "--create-namespace",
    ])?;
    helm(&[
        "uninstall",
        name,
        "-n",
        ns,
        "--keep-history",
        "--cascade",
        "foreground",
        "--wait",
    ])?;
    // Helm can answer before the Deployment is gone, and the engine would find it.
    let deployments = Api::<Deployment>::namespaced(cluster.client().clone(), ns);
    timeout(Duration::from_secs(120), async {
        while !deployments
            .list_metadata(&ListParams::default())
            .await?
            .items
            .is_empty()
        {
            sleep(Duration::from_secs(1)).await;
        }
        Ok::<_, kube::Error>(())
    })
    .await
    .map_err(|error| format!("a Deployment is left in {ns} after the uninstall: {error}"))??;

    let message = match &install(cluster, run, id).await {
        Err(RunError::Plan(
            error @ PlanError::ReleaseHistory {
                component,
                release,
                namespace,
            },
        )) if component == id && release == name && namespace == ns => error.to_string(),
        Err(other) => {
            return Err(format!("expected ReleaseHistory for {ns}/{name}, got {other}").into());
        }
        Ok(_) => return Err("installed Reloader over kept Helm history".into()),
    };
    let command = message
        .split_once('`')
        .and_then(|(_, rest)| rest.split_once('`'))
        .and_then(|(command, _)| command.strip_prefix("helm "))
        .ok_or_else(|| format!("missing Helm command in {message}"))?;
    helm(&command.split_whitespace().collect::<Vec<_>>())?;

    let secrets = Api::<Secret>::namespaced(cluster.client().clone(), ns);
    let selector = ListParams::default().labels(&format!("owner=helm,name={name}"));
    if !secrets.list_metadata(&selector).await?.items.is_empty() {
        return Err(format!("Helm still has history after following: {message}").into());
    }
    Ok(())
}

fn helm(args: &[&str]) -> Result {
    let output = Command::new("helm").args(args).output()?;
    if !output.status.success() {
        return Err(format!(
            "helm {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(())
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    // Deployment ready.
    ctx.apply::<ConfigMap>(DEPLOYMENT_READY).await?;
    ctx.apply::<Deployment>(DEPLOYMENT_READY_2).await?;
    ctx.ready(Some("catalog-smoke"), "deployment/smoke", 180)
        .await?;
    // Rolls on configmap change. Reloader acts on an update of a ConfigMap it
    // already holds, and treats the first sight of one as an add. Ready does not
    // say its watch has listed the ConfigMap, so a change made too early is
    // missed. Change the ConfigMap again until the pod template shows a reload.
    let mut reloaded = false;
    for revision in 2..=ATTEMPTS + 1 {
        ctx.apply::<ConfigMap>(&config_map(revision)).await?;
        if ctx
            .until(
                Some("catalog-smoke"),
                "deployment/smoke",
                ATTEMPT_SECONDS,
                |o| {
                    typed::<Deployment>(o, |x| {
                        x.spec
                            .and_then(|spec| spec.template.metadata)
                            .and_then(|meta| meta.annotations)
                            .is_some_and(|a| {
                                a.contains_key("reloader.stakater.com/last-reloaded-from")
                            })
                    })
                },
            )
            .await
            .is_ok()
        {
            reloaded = true;
            break;
        }
    }
    if !reloaded {
        return Err("Reloader did not reload the deployment after any ConfigMap change".into());
    }
    ctx.until(Some("catalog-smoke"), "deployment/smoke", 180, |o| {
        typed::<Deployment>(o, |x| x.metadata.generation.is_some_and(|g| g >= 2))
    })
    .await?;
    ctx.ready(Some("catalog-smoke"), "deployment/smoke", 180)
        .await?;
    Ok(())
}

/// How many `ConfigMap` changes to try.
const ATTEMPTS: u32 = 5;
/// How long to wait for a reload after each change.
const ATTEMPT_SECONDS: u64 = 40;

/// The `ConfigMap` with the given revision.
fn config_map(revision: u32) -> String {
    format!(
        "apiVersion: v1\nkind: ConfigMap\nmetadata: {{name: smoke, namespace: catalog-smoke}}\ndata: {{revision: \"{revision}\"}}\n"
    )
}

/// `ConfigMap` applied for deployment-ready.
const DEPLOYMENT_READY: &str = r#"apiVersion: v1
kind: ConfigMap
metadata: {name: smoke, namespace: catalog-smoke}
data: {revision: "1"}
"#;

/// `Deployment` applied for deployment-ready.
const DEPLOYMENT_READY_2: &str = r#"apiVersion: apps/v1
kind: Deployment
metadata:
  name: smoke
  namespace: catalog-smoke
  annotations: {reloader.stakater.com/auto: "true"}
spec:
  selector: {matchLabels: {app: smoke}}
  template:
    metadata: {labels: {app: smoke}}
    spec:
      containers:
        - name: pause
          image: registry.k8s.io/pause:3.10
          envFrom: [{configMapRef: {name: smoke}}]
"#;
