//! Test data for tempo.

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
        service: "tempo",
        port: 3200,
        path: "/ready",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 300)
    .await?;
    ctx.apply::<Job>(PROBE).await?;
    ctx.ready(None, "job/e2e-traces", 600).await?;
    Ok(())
}

/// The Job that writes and reads back.
const PROBE: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-traces}
spec:
  backoffLimit: 0
  activeDeadlineSeconds: 600
  template:
    metadata:
      # e2e refuses any pod in the namespace without the template label.
      labels: {templates.zeabur.com/template: tempo}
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
              now=$(date +%s)
              id=5b8efff798038103d269b633813fc60c
              curl -sf -H 'Content-Type: application/json' http://tempo:4318/v1/traces \
                -d "{\"resourceSpans\":[{\"resource\":{\"attributes\":[{\"key\":\"service.name\",\"value\":{\"stringValue\":\"e2e\"}}]},\"scopeSpans\":[{\"spans\":[{\"traceId\":\"$id\",\"spanId\":\"eee19b7ec3c1b174\",\"name\":\"checkout\",\"kind\":2,\"startTimeUnixNano\":\"${now}000000000\",\"endTimeUnixNano\":\"${now}500000000\"}]}]}]}" || exit 1
              # The gRPC port speaks HTTP/2. This check proves that it is open, not that it stores spans.
              curl -s --http2-prior-knowledge -o /dev/null -w 'gRPC port: %{http_code}\n' http://tempo:4317/ || exit 1
              get() {
                for _ in $(seq 60); do
                  answer=$(curl -sG "$@")
                  case "$answer" in *checkout*) echo "$answer"; return 0 ;; esac
                  sleep 3
                done
                echo "$answer"
                return 1
              }
              get "http://tempo:3200/api/traces/$id" || exit 1
              get --data-urlencode 'q={ resource.service.name = "e2e" }' http://tempo:3200/api/search
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
