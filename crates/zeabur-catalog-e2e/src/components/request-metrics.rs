//! Test data for request-metrics.

use std::fmt::Write as _;

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::Service;
use k8s_openapi::api::networking::v1::Ingress;

use super::ComponentTest;
use crate::checks::{Context, Http};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Two Services whose namespace and name read the same when hyphens join them.
const ROUTED: [(&str, &str); 2] = [("shop", "api-web"), ("shop-api", "web")];

/// Sends requests through Traefik and reads them back from VictoriaMetrics.
async fn check(ctx: &mut Context<'_>) -> Result {
    app(ctx, "catalog-smoke", "front").await?;
    // The app answers `/health` with the status it was last sent.
    let failing = Http {
        service: "front",
        port: 80,
        path: "/health",
        post: Some("500"),
        status: 200,
        contains: "",
    };
    failing.check(ctx, 60).await?;
    ctx.apply::<Ingress>(INGRESS).await?;
    ctx.apply_custom(GATEWAY).await?;
    ctx.apply_custom(OWN_RULE).await?;
    ctx.create_namespace("quiet", "baseline").await?;
    for (namespace, name) in ROUTED {
        ctx.create_namespace(namespace, "baseline").await?;
        app(ctx, namespace, name).await?;
        ctx.apply_custom(&route(namespace, name)).await?;
    }

    // `/health` comes after `/front`: by then Traefik knows the Pod, so it adds no 5xx of its own.
    for (path, status, times) in [
        ("/front", 200, 3),
        ("/health", 500, 2),
        ("/shop", 200, 4),
        ("/shop-api?wait=1s", 200, 1),
    ] {
        for _ in 0..times {
            through_traefik(ctx, path, status).await?;
        }
    }

    for (namespace, service, code, requests) in [
        ("catalog-smoke", "front", "2xx", 3),
        ("catalog-smoke", "front", "5xx", 2),
        ("shop", "api-web", "2xx", 4),
        ("shop-api", "web", "2xx", 1),
    ] {
        let series = format!(r#"namespace="{namespace}",service="{service}",code="{code}""#);
        let total = format!("sum(sum_over_time(service_requests{{{series}}}[15m]))");
        metric(ctx, &total, &format!(r#","{requests}"]"#)).await?;
    }
    // The one request to `shop-api/web` took a second; the others took far less.
    for ((namespace, service), slow) in ROUTED.into_iter().zip(["0", "1"]) {
        let latency = format!(
            r#"histogram_quantile(0.9, sum by (vmrange) (sum_over_time(service_request_duration_seconds_bucket{{namespace="{namespace}",service="{service}",code="2xx"}}[15m]))) > bool 0.9"#
        );
        metric(ctx, &latency, &format!(r#","{slow}"]"#)).await?;
    }
    // A namespace that got no request is counted too, for a reader held to that namespace.
    metric(
        ctx,
        r#"service_requests_counted{namespace="quiet"}"#,
        r#","1"]"#,
    )
    .await?;
    // A person's own rules, in any namespace, still run in the other vmalert.
    metric(ctx, "catalog_e2e_own_rule", r#","7"]"#).await
}

/// Waits for Traefik to answer `path` with `status`. A route that Traefik has not read yet gets a
/// 404 without a Service, which no series counts.
async fn through_traefik(ctx: &mut Context<'_>, path: &str, status: u16) -> Result {
    let answer = Http {
        service: "traefik",
        port: 80,
        path,
        post: None,
        status,
        contains: "",
    };
    within(ctx, "traefik", &answer, 120).await
}

/// Waits for VictoriaMetrics to answer the `MetricsQL` `query` with `value`. A rule counts a minute
/// up to 90 seconds after it ends.
async fn metric(ctx: &mut Context<'_>, query: &str, value: &str) -> Result {
    let mut path = "/api/v1/query?query=".to_owned();
    for byte in query.bytes() {
        write!(path, "%{byte:02X}")?;
    }
    let answer = Http {
        service: "vmsingle-vm-victoria-metrics-k8s-stack",
        port: 8428,
        path: &path,
        post: None,
        status: 200,
        contains: value,
    };
    within(ctx, "observability", &answer, 240)
        .await
        .map_err(|error| format!("{query}: {error}").into())
}

/// Runs an HTTP check against a Service of another namespace.
pub(super) async fn within(
    ctx: &mut Context<'_>,
    namespace: &str,
    http: &Http<'_>,
    seconds: u64,
) -> Result {
    let smoke = std::mem::replace(&mut ctx.namespace, namespace.to_owned());
    let answered = http.check(ctx, seconds).await;
    ctx.namespace = smoke;
    answered
}

/// Runs an app that answers 200, and on `/health` the status last posted there.
pub(super) async fn app(ctx: &mut Context<'_>, namespace: &str, name: &str) -> Result {
    ctx.apply::<Deployment>(&format!(
        "apiVersion: apps/v1
kind: Deployment
metadata: {{name: {name}, namespace: {namespace}}}
spec:
  selector: {{matchLabels: {{app: {name}}}}}
  template:
    metadata: {{labels: {{app: {name}}}}}
    spec:
      containers:
        - name: whoami
          image: traefik/whoami:v1.11.0@sha256:200689790a0a0ea48ca45992e0450bc26ccab5307375b41c84dfc4f2475937ab
"
    ))
    .await?;
    ctx.apply::<Service>(&format!(
        "apiVersion: v1
kind: Service
metadata: {{name: {name}, namespace: {namespace}}}
spec:
  selector: {{app: {name}}}
  ports: [{{port: 80}}]
"
    ))
    .await?;
    ctx.ready(Some(namespace), &format!("deployment/{name}"), 180)
        .await
}

/// The `HTTPRoute` of one Service, at the path of its namespace.
fn route(namespace: &str, name: &str) -> String {
    format!(
        "apiVersion: gateway.networking.k8s.io/v1
kind: HTTPRoute
metadata: {{name: {name}, namespace: {namespace}}}
spec:
  parentRefs: [{{name: request-metrics, namespace: catalog-smoke}}]
  rules:
    - matches: [{{path: {{type: Exact, value: /{namespace}}}}}]
      backendRefs: [{{name: {name}, port: 80}}]
"
    )
}

/// Traefik's `web` entry point, for routes of every namespace.
const GATEWAY: &str = "apiVersion: gateway.networking.k8s.io/v1
kind: Gateway
metadata: {name: request-metrics, namespace: catalog-smoke}
spec:
  gatewayClassName: traefik
  listeners:
    - {name: web, port: 8000, protocol: HTTP, allowedRoutes: {namespaces: {from: All}}}
";

/// A rule that a person keeps in their own namespace.
const OWN_RULE: &str = "apiVersion: operator.victoriametrics.com/v1beta1
kind: VMRule
metadata: {name: own, namespace: catalog-smoke}
spec:
  groups:
    - name: own
      interval: 15s
      rules: [{record: catalog_e2e_own_rule, expr: vector(7)}]
";

/// Two paths of the app in `catalog-smoke`.
const INGRESS: &str = "apiVersion: networking.k8s.io/v1
kind: Ingress
metadata: {name: front, namespace: catalog-smoke}
spec:
  rules:
    - http:
        paths:
          - path: /front
            pathType: Exact
            backend: {service: {name: front, port: {number: 80}}}
          - path: /health
            pathType: Exact
            backend: {service: {name: front, port: {number: 80}}}
";
