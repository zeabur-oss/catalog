//! Test data for reloader.

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::ConfigMap;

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

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    // Deployment ready.
    ctx.apply::<ConfigMap>(DEPLOYMENT_READY).await?;
    ctx.apply::<Deployment>(DEPLOYMENT_READY_2).await?;
    ctx.ready(Some("catalog-smoke"), "deployment/smoke", 180)
        .await?;
    // Rolls on configmap change.
    ctx.apply::<ConfigMap>(ROLLS_ON_CONFIGMAP_CHANGE).await?;
    ctx.until(Some("catalog-smoke"), "deployment/smoke", 180, |o| {
        typed::<Deployment>(o, |x| {
            x.spec
                .and_then(|spec| spec.template.metadata)
                .and_then(|meta| meta.annotations)
                .is_some_and(|a| a.contains_key("reloader.stakater.com/last-reloaded-from"))
        })
    })
    .await?;
    ctx.until(Some("catalog-smoke"), "deployment/smoke", 180, |o| {
        typed::<Deployment>(o, |x| x.metadata.generation == Some(2))
    })
    .await?;
    ctx.ready(Some("catalog-smoke"), "deployment/smoke", 180)
        .await?;
    Ok(())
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

/// `ConfigMap` applied for rolls-on-configmap-change.
const ROLLS_ON_CONFIGMAP_CHANGE: &str = r#"apiVersion: v1
kind: ConfigMap
metadata: {name: smoke, namespace: catalog-smoke}
data: {revision: "2"}
"#;
