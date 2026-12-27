//! Test data for victoriatraces.

use k8s_openapi::api::batch::v1::Job;
use kube::api::ListParams;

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
        "vtsingles.operator.victoriametrics.com/victoriatraces",
        600,
        |o| field(o, "/status/updateStatus", "operational"),
    )
    .await?;
    let selector = ListParams::default().labels("templates.zeabur.com/template=victoriatraces");
    let ip = ctx
        .pods()
        .list(&selector)
        .await?
        .items
        .into_iter()
        .find_map(|pod| pod.status?.pod_ip)
        .ok_or("VictoriaTraces has no Pod address")?;
    ctx.apply::<Job>(&PROBE.replace("POD_IP", &ip)).await?;
    ctx.ready(None, "job/e2e-traces", 600).await?;
    Ok(())
}

/// The Job that writes a trace and reads it back, and checks that the gRPC port, which would ask
/// for no password, is closed.
const PROBE: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-traces}
spec:
  backoffLimit: 3
  activeDeadlineSeconds: 600
  template:
    metadata:
      # e2e refuses any pod in the namespace without the template label.
      labels: {templates.zeabur.com/template: victoriatraces}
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
              url=http://victoriatraces:10428
              for path in /select/vmui/ /metrics /select/jaeger/api/services /insert/opentelemetry/v1/traces; do
                code=$(curl -s -o /dev/null -w '%{http_code}' "$url$path")
                echo "$path without the password: $code"
                [ "$code" = 401 ] || exit 1
              done

              auth="admin:$PASSWORD"
              now=$(date +%s)
              id=5b8efff798038103d269b633813fc60c
              curl -sf -u "$auth" -H 'Content-Type: application/json' "$url/insert/opentelemetry/v1/traces" \
                -d "{\"resourceSpans\":[{\"resource\":{\"attributes\":[{\"key\":\"service.name\",\"value\":{\"stringValue\":\"e2e\"}}]},\"scopeSpans\":[{\"scope\":{\"name\":\"e2e\"},\"spans\":[{\"traceId\":\"$id\",\"spanId\":\"eee19b7ec3c1b174\",\"name\":\"checkout\",\"kind\":2,\"startTimeUnixNano\":\"${now}000000000\",\"endTimeUnixNano\":\"${now}500000000\"}]}]}]}" || exit 1
              get() {
                for _ in $(seq 60); do
                  answer=$(curl -s -u "$auth" "$url$1")
                  case "$answer" in *"$2"*) echo "$answer"; return 0 ;; esac
                  sleep 3
                done
                echo "$1: $answer"
                return 1
              }
              get /select/jaeger/api/services e2e || exit 1
              get "/select/jaeger/api/traces/$id" checkout || exit 1
              # The template sets no NetworkPolicy, so both Pods allow traffic on all ports.
              # Require a failed connection (7). A gRPC listener can reject HTTP after connecting.
              curl -sf -m 5 -u "$auth" http://POD_IP:10428/metrics > /dev/null || exit 1
              curl -s -m 5 http://POD_IP:4317/
              [ "$?" = 7 ]
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: victoriatraces-auth, key: password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
