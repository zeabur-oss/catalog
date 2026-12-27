//! Test data for traefik.

use std::time::Duration;

use k8s_openapi::api::networking::v1::Ingress;
use serde_json::json;
use zeabur_catalog_engine::inputs::Settings;

use super::ComponentTest;
use super::request_metrics::{app, within};
use crate::checks::{Context, Http};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        settings: Settings {
            releases: [
                // kind has no external load balancer.
                (
                    "traefik".to_owned(),
                    json!({"service": {"spec": {"type": "NodePort"}}})
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                ),
            ]
            .into(),
            secrets: std::collections::BTreeMap::new(),
        },
        check: Some(|ctx| Box::pin(check(ctx))),
        reinstall: Some(|_| Box::pin(async { Ok(()) })),
        ..ComponentTest::default()
    }
}

/// An upload that takes longer than Traefik's own limit of 60 seconds reaches its service.
async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.chart("traefik", "deployment/traefik").await?;
    app(ctx, "catalog-smoke", "uploads").await?;
    ctx.apply::<Ingress>(INGRESS).await?;
    let mut request = Http {
        service: "traefik",
        port: 80,
        path: "/health",
        post: None,
        status: 200,
        contains: "",
    };
    within(ctx, "traefik", &request, 120).await?;
    // The app reads the whole body before it answers.
    request.post = Some("200");
    let smoke = std::mem::replace(&mut ctx.namespace, "traefik".to_owned());
    let answered = request.check_slow(ctx, Duration::from_secs(75)).await;
    ctx.namespace = smoke;
    answered
}

const INGRESS: &str = "apiVersion: networking.k8s.io/v1
kind: Ingress
metadata: {name: uploads, namespace: catalog-smoke}
spec:
  rules:
    - http:
        paths:
          - path: /health
            pathType: Exact
            backend: {service: {name: uploads, port: {number: 80}}}
";
