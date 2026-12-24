//! Test data for victoriametrics.

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::ConfigMap;

use super::TemplateTest;
use crate::checks::{Context, field};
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
    ctx.until(
        None,
        "vmsingles.operator.victoriametrics.com/victoriametrics",
        600,
        |o| field(o, "/status/updateStatus", "operational"),
    )
    .await?;
    // A target that a person adds to the ConfigMap is scraped without a restart.
    ctx.apply::<ConfigMap>(SCRAPE).await?;
    ctx.apply::<Job>(PROBE).await?;
    ctx.ready(None, "job/e2e-metrics", 600).await?;
    Ok(())
}

/// The scrape configuration with a target: the store itself, through its Service.
const SCRAPE: &str = r#"apiVersion: v1
kind: ConfigMap
metadata: {name: victoriametrics-scrape}
data:
  scrape.yaml: |
    scrape_configs:
      - job_name: e2e-app
        basic_auth: {username: admin, password: "%{httpAuth_password}"}
        static_configs:
          - targets: ["victoriametrics:8428"]
"#;

/// The Job that writes a metric and reads it back.
const PROBE: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-metrics}
spec:
  backoffLimit: 3
  activeDeadlineSeconds: 600
  template:
    metadata:
      # e2e refuses any pod in the namespace without the template label.
      labels: {templates.zeabur.com/template: victoriametrics}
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
              url=http://victoriametrics:8428
              for path in /vmui/ /metrics '/api/v1/query?query=up' /targets; do
                code=$(curl -s -o /dev/null -w '%{http_code}' "$url$path")
                echo "$path without the password: $code"
                [ "$code" = 401 ] || exit 1
              done
              code=$(curl -s -o /dev/null -w '%{http_code}' -d 'e2e_orders 1' "$url/api/v1/import/prometheus")
              echo "write without the password: $code"
              [ "$code" = 401 ] || exit 1
              curl -sf -u "admin:$PASSWORD" -d 'e2e_orders{shop="a"} 42' "$url/api/v1/import/prometheus" || exit 1
              query() {
                for _ in $(seq 60); do
                  answer=$(curl -s -u "admin:$PASSWORD" --data-urlencode "query=$1" "$url/api/v1/query")
                  case "$answer" in *"$2"*) echo "$answer"; return 0 ;; esac
                  sleep 5
                done
                echo "$1: $answer"
                return 1
              }
              query 'e2e_orders{shop="a"}' '"42"' || exit 1
              query 'up{job="e2e-app"} == 1' '"job":"e2e-app"'
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: victoriametrics-auth, key: password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
