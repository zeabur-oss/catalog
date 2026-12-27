//! Test data for grafana.

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::Secret;
use kube::api::DynamicObject;

use super::TemplateTest;
use crate::checks::{Context, Http, condition, object};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        setup: Some(setup),
        inputs: [
            "prometheus",
            "victoriametrics",
            "loki",
            "tempo",
            "victoriatraces",
        ]
        .map(|store| (store.to_owned(), format!("e2e-{store}")))
        .into(),
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Makes the objects to apply before the template.
fn setup() -> Result<Vec<DynamicObject>> {
    ["victoriametrics", "victoriatraces"]
        .into_iter()
        .map(|store| object::<Secret>(&SETUP.replace("STORE", store)))
        .collect()
}

/// Exercises the installed template.
async fn check(ctx: &mut Context<'_>) -> Result {
    // Postgresql-ready.
    ctx.until(None, "clusters.postgresql.cnpg.io/grafana-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Grafana-ready.
    Http {
        service: "grafana",
        port: 3000,
        path: "/api/health",
        post: None,
        status: 200,
        contains: "\"database\": \"ok\"",
    }
    .check(ctx, 600)
    .await?;
    // Authentication-required.
    Http {
        service: "grafana",
        port: 3000,
        path: "/api/org",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    ctx.apply::<Job>(&JOB.replace("PHASE", "offline")).await?;
    ctx.ready(None, "job/e2e-offline", 180).await?;
    super::victoriametrics::destination(ctx, "grafana").await?;
    ctx.apply::<Job>(&JOB.replace("PHASE", "online")).await?;
    ctx.ready(None, "job/e2e-online", 180).await?;
    Ok(())
}

/// The Secret of a store, applied before the template.
const SETUP: &str = r"apiVersion: v1
kind: Secret
metadata: {name: e2e-STORE-auth}
stringData: {password: e2e-store}
";

/// Query the provisioned source before and after the store starts.
const JOB: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-PHASE}
spec:
  activeDeadlineSeconds: 150
  backoffLimit: 4
  template:
    metadata:
      labels: {templates.zeabur.com/template: grafana}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext: {runAsNonRoot: true, runAsUser: 1000, seccompProfile: {type: RuntimeDefault}}
      containers:
        - name: check
          image: curlimages/curl:8.24.0@sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c
          command: [sh, -ec]
          args:
            - |
              url=http://grafana:3000/api/datasources
              grafana() { curl -sS -m 10 -u "admin:$PASSWORD" "$@"; }
              for source in prometheus:9090 victoriametrics:8428 loki:3100 tempo:3200 victoriatraces:10428/select/jaeger; do
                answer=$(grafana -f "$url/uid/${source%%:*}")
                case "$answer" in *"\"http://e2e-$source\""*) ;; *) echo "wrong URL for $source"; exit 1 ;; esac
              done
              query="$url/proxy/uid/victoriametrics/api/v1/query?query=e2e_orders"
              if [ PHASE = offline ]; then
                status=$(grafana -o /dev/null -w '%{http_code}' "$query")
                case "$status" in 5??) exit 0 ;; *) echo "offline: $status"; exit 1 ;; esac
              fi
              grafana -f "${query}_missing" | grep -F '"result":[]'
              curl -fsS -m 10 -u admin:e2e-store -d 'e2e_orders 42' http://e2e-victoriametrics:8428/api/v1/import/prometheus
              grafana -f "$query" | grep -F '"42"'
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: grafana-secrets, key: admin-password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
