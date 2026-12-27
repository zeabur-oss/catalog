//! Test data for zeabur-builder.

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::networking::v1::NetworkPolicy;
use serde_json::json;
use zeabur_catalog_engine::inputs::Settings;
use zeabur_catalog_format::values::Values;

use super::ComponentTest;
use crate::checks::{Context, condition, field};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    let values = Values::from_iter([(
        "admissionPolicy".to_owned(),
        json!({"extraAudiences":["api://catalog-e2e"]}),
    )]);
    ComponentTest {
        settings: Settings {
            releases: [("builder".to_owned(), values)].into(),
            ..Settings::default()
        },
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.chart("zot", "statefulset/zot").await?;
    // Ready.
    ctx.until(Some("zot"), "certificate/zot-tls", 180, |o| {
        condition(o, "Ready")
    })
    .await?;
    ctx.ready(Some("zot"), "statefulset/zot", 180).await?;
    // Tls v2.
    ctx.apply::<NetworkPolicy>(TLS_V2).await?;
    ctx.apply::<Job>(TLS_V2_2).await?;
    ctx.ready(Some("zot"), "job/smoke", 180).await?;
    // Builder ready.
    ctx.ready(Some("builder-system"), "deployment/zeabur-builder", 180)
        .await?;
    ctx.ready(
        None,
        "CustomResourceDefinition/builds.builder.zeabur.com",
        180,
    )
    .await?;
    // Agent.
    ctx.apply_custom(CLUSTER_BUILDER).await?;
    ctx.apply_custom(AGENT).await?;
    ctx.until(None, "clusterbuilders.builder.zeabur.com/agent", 180, |o| {
        field(
            o,
            "/spec/agent/model/auth/tokenExchange/serviceAccountName",
            "builder-agent",
        )
    })
    .await?;
    ctx.all(
        Some("catalog-smoke"),
        "buildruns.builder.zeabur.com",
        "builder.zeabur.com/build=smoke",
        180,
        |o| field(o, "/status/reason", "ModelKeyMissing"),
    )
    .await?;
    Ok(())
}

/// `NetworkPolicy` applied for tls-v2.
const TLS_V2: &str = r"apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata: {name: smoke-probe, namespace: zot}
spec:
  podSelector:
    matchLabels: {app.kubernetes.io/name: zot}
  policyTypes: [Ingress]
  ingress:
    - from:
        - podSelector:
            matchLabels: {catalog.zeabur.com/smoke: tls-v2}
      ports:
        - {port: 5000, protocol: TCP}
";

/// `Job` applied for tls-v2.
const TLS_V2_2: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: smoke, namespace: zot}
spec:
  backoffLimit: 6
  activeDeadlineSeconds: 165
  template:
    metadata:
      labels: {catalog.zeabur.com/smoke: tls-v2}
    spec:
      restartPolicy: Never
      securityContext:
        runAsNonRoot: true
        runAsUser: 65532
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: curl
          image: curlimages/curl:8.24.0@sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c
          securityContext:
            allowPrivilegeEscalation: false
            capabilities: {drop: [ALL]}
          args: [-sSf, --max-time, "10", --retry-max-time, "140", --retry, "10", --retry-connrefused, --cacert, /tls/ca.crt, "https://zot.zot.svc:5000/v2/"]
          volumeMounts: [{name: tls, mountPath: /tls}]
      volumes: [{name: tls, secret: {secretName: zot-tls}}]
"#;

/// The administrator creates the agent after the chart is installed.
const CLUSTER_BUILDER: &str = r"apiVersion: builder.zeabur.com/v1alpha1
kind: ClusterBuilder
metadata: {name: agent}
spec:
  type: agent
  frontend: {type: dockerfile.v0}
  agent:
    model:
      provider: openai
      model: catalog-e2e
      baseUrl: https://model.invalid/v1
      auth:
        type: tokenExchange
        tokenExchange:
          serviceAccountName: builder-agent
          audience: api://catalog-e2e
          url: https://token.invalid/token
          subjectField: subject_token
          form: {grant_type: 'urn:ietf:params:oauth:grant-type:token-exchange'}
";

/// `Build` applied for agent.
const AGENT: &str = r#"apiVersion: builder.zeabur.com/v1alpha1
kind: Build
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  source:
    type: archive
    archive: {digest: "sha256:0000000000000000000000000000000000000000000000000000000000000000"}
  builderRef: agent
"#;
