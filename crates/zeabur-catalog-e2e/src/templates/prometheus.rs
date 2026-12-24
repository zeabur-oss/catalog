//! Test data for prometheus.

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::ConfigMap;

use super::TemplateTest;
use crate::checks::{Context, Http};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Exercises the installed template.
async fn check(ctx: &mut Context<'_>) -> Result {
    Http {
        service: "prometheus",
        port: 9090,
        path: "/-/ready",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 300)
    .await?;
    // A target that a person adds to the ConfigMap is scraped without a restart.
    ctx.apply::<ConfigMap>(CONFIG).await?;
    ctx.apply::<Job>(PROBE).await?;
    ctx.ready(None, "job/e2e-query", 600).await?;
    Ok(())
}

/// The configuration with one more target: Prometheus through its Service.
const CONFIG: &str = r#"apiVersion: v1
kind: ConfigMap
metadata: {name: prometheus-config}
data:
  prometheus.yml: |
    global:
      scrape_interval: 10s
    scrape_configs:
      - job_name: e2e-app
        static_configs:
          - targets: ["prometheus:9090"]
"#;

/// The Job that waits for a sample of the new target. The endpoints that delete metrics and stop
/// the server are off.
const PROBE: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-query}
spec:
  backoffLimit: 0
  activeDeadlineSeconds: 600
  template:
    metadata:
      # e2e refuses any pod in the namespace without the template label.
      labels: {templates.zeabur.com/template: prometheus}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 1000
        runAsGroup: 1000
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: curl
          image: curlimages/curl:8.24.0@sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c
          command:
            - sh
            - -c
            - |
              url=http://prometheus:9090
              for path in '/api/v1/admin/tsdb/delete_series?match[]=up' /-/quit; do
                code=$(curl -sg -o /dev/null -w '%{http_code}' -X POST "$url$path")
                echo "$path: $code"
                [ "$code" -ge 400 ] || exit 1
              done
              for _ in $(seq 60); do
                answer=$(curl -s --data-urlencode 'query=up{job="e2e-app"} == 1' "$url/api/v1/query")
                case "$answer" in *'"job":"e2e-app"'*) echo "$answer"; exit 0 ;; esac
                sleep 5
              done
              echo "$answer"
              exit 1
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
