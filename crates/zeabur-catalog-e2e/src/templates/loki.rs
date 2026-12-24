//! Test data for loki.

use k8s_openapi::api::batch::v1::Job;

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
        service: "loki",
        port: 3100,
        path: "/ready",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 300)
    .await?;
    ctx.apply::<Job>(PROBE).await?;
    ctx.ready(None, "job/e2e-logs", 600).await?;
    Ok(())
}

/// The Job that writes and reads back.
const PROBE: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-logs}
spec:
  backoffLimit: 0
  activeDeadlineSeconds: 600
  template:
    metadata:
      # e2e refuses any pod in the namespace without the template label.
      labels: {templates.zeabur.com/template: loki}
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
              url=http://loki:3100
              now=$(date +%s)000000000
              curl -sf -H 'Content-Type: application/json' "$url/loki/api/v1/push" \
                -d "{\"streams\":[{\"stream\":{\"app\":\"e2e\"},\"values\":[[\"$now\",\"pushed line\"]]}]}" || exit 1
              curl -sf -H 'Content-Type: application/json' "$url/otlp/v1/logs" \
                -d "{\"resourceLogs\":[{\"resource\":{\"attributes\":[{\"key\":\"service.name\",\"value\":{\"stringValue\":\"e2e-otlp\"}}]},\"scopeLogs\":[{\"logRecords\":[{\"timeUnixNano\":\"$now\",\"body\":{\"stringValue\":\"otlp line\"}}]}]}]}" || exit 1
              query() {
                for _ in $(seq 30); do
                  answer=$(curl -sG --data-urlencode "query=$1" "$url/loki/api/v1/query_range")
                  case "$answer" in *"$2"*) echo "$answer"; return 0 ;; esac
                  sleep 2
                done
                echo "$1: $answer"
                return 1
              }
              query '{app="e2e"}' 'pushed line' || exit 1
              query '{service_name="e2e-otlp"}' 'otlp line' || exit 1
              code=$(curl -s -o /dev/null -w '%{http_code}' -X POST -G --data-urlencode 'query={app="e2e"}' --data-urlencode start=0 "$url/loki/api/v1/delete")
              echo "delete: $code"
              [ "$code" -ge 400 ]
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
