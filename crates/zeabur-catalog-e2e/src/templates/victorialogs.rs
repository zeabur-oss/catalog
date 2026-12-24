//! Test data for victorialogs.

use k8s_openapi::api::batch::v1::Job;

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
        "vlsingles.operator.victoriametrics.com/victorialogs",
        600,
        |o| field(o, "/status/updateStatus", "operational"),
    )
    .await?;
    ctx.apply::<Job>(PROBE).await?;
    ctx.ready(None, "job/e2e-logs", 600).await?;
    Ok(())
}

/// The Job that writes log lines and reads them back.
const PROBE: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-logs}
spec:
  backoffLimit: 0
  activeDeadlineSeconds: 600
  template:
    metadata:
      # e2e refuses any pod in the namespace without the template label.
      labels: {templates.zeabur.com/template: victorialogs}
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
              url=http://victorialogs:9428
              for path in /select/vmui/ /metrics '/select/logsql/query?query=*' /insert/opentelemetry/v1/logs /insert/jsonline; do
                code=$(curl -s -o /dev/null -w '%{http_code}' "$url$path")
                echo "$path without the password: $code"
                [ "$code" = 401 ] || exit 1
              done

              auth="admin:$PASSWORD"
              now=$(date +%s)
              curl -sf -u "$auth" -H 'Content-Type: application/stream+json' "$url/insert/jsonline?_stream_fields=app&_time_field=time&_msg_field=message" \
                -d "{\"time\":\"${now}000\",\"app\":\"e2e\",\"message\":\"json line\"}" || exit 1
              curl -sf -u "$auth" -H 'Content-Type: application/json' "$url/insert/loki/api/v1/push" \
                -d "{\"streams\":[{\"stream\":{\"app\":\"e2e\"},\"values\":[[\"${now}000000000\",\"loki line\"]]}]}" || exit 1
              for line in 'json line' 'loki line'; do
                for _ in $(seq 30); do
                  answer=$(curl -s -u "$auth" --data-urlencode "query={app=\"e2e\"} \"$line\"" "$url/select/logsql/query")
                  case "$answer" in *"$line"*) echo "$answer"; continue 2 ;; esac
                  sleep 2
                done
                echo "$line is missing"
                exit 1
              done
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: victorialogs-auth, key: password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
