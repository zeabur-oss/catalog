//! Test data for opentelemetry-collector.

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::{Secret, Service};
use kube::api::DynamicObject;

use super::TemplateTest;
use crate::checks::{Context, object};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        setup: Some(setup),
        inputs: [
            "victoriametrics",
            "victorialogs",
            "victoriatraces",
            "loki",
            "tempo",
        ]
        .map(|store| (store.to_owned(), "e2e-stores".to_owned()))
        .into(),
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Makes the objects to apply before the template.
fn setup() -> Result<Vec<DynamicObject>> {
    Ok(vec![
        object::<Secret>(PASSWORD)?,
        object::<Service>(STORES)?,
    ])
}

/// Exercises the installed template.
async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.apply::<Job>(SEND).await?;
    ctx.ready(None, "job/e2e-telemetry", 300).await?;
    Ok(())
}

/// The Secret of a store with a password.
const PASSWORD: &str = r"apiVersion: v1
kind: Secret
metadata: {name: e2e-stores-auth}
stringData: {password: e2e-password}
";

/// The address of the stores that the Job plays.
const STORES: &str = r"apiVersion: v1
kind: Service
metadata: {name: e2e-stores}
spec:
  selector: {app: e2e-telemetry}
  ports:
    - {name: victoriametrics, port: 8428}
    - {name: victorialogs, port: 9428}
    - {name: victoriatraces, port: 10428}
    - {name: loki, port: 3100}
    - {name: tempo, port: 4318}
";

/// The Job that sends a trace, a metric and a log to the collector, and waits for them as each
/// store, with the password where the store has one.
const SEND: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-telemetry}
spec:
  backoffLimit: 3
  activeDeadlineSeconds: 280
  template:
    metadata:
      labels:
        app: e2e-telemetry
        templates.zeabur.com/template: opentelemetry-collector
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 1000
        runAsGroup: 1000
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: telemetry
          image: docker.io/library/python:3.14-alpine@sha256:9d944bbbe74e157fd2489f44c5217fdf29c5edde90a11f1a99626570ae0ce193
          command:
            - python
            - -uc
            - |
              import base64, gzip, json, threading, time, urllib.request
              from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

              password = "Basic " + base64.b64encode(b"admin:e2e-password").decode()
              expected = {
                  (8428, "/opentelemetry/v1/metrics", password, b"e2e_orders"),
                  (9428, "/insert/opentelemetry/v1/logs", password, b"e2e log line"),
                  (10428, "/insert/opentelemetry/v1/traces", password, b"e2e span"),
                  (3100, "/otlp/v1/logs", None, b"e2e log line"),
                  (4318, "/v1/traces", None, b"e2e span"),
              }
              seen = set()

              class Store(BaseHTTPRequestHandler):
                  def do_POST(self):
                      body = self.rfile.read(int(self.headers["Content-Length"]))
                      if self.headers.get("Content-Encoding") == "gzip":
                          body = gzip.decompress(body)
                      at = (self.server.server_port, self.path, self.headers.get("Authorization"))
                      found = {e for e in expected if e[:3] == at and e[3] in body}
                      print(at, "expected" if found else body)
                      seen.update(found)
                      self.send_response(200)
                      self.end_headers()

              for port in (8428, 9428, 10428, 3100, 4318):
                  server = ThreadingHTTPServer(("", port), Store)
                  threading.Thread(target=server.serve_forever, daemon=True).start()

              now = str(time.time_ns())
              resource = {"attributes": [
                  {"key": "service.name", "value": {"stringValue": "e2e-app"}}]}
              point = {"timeUnixNano": now, "asInt": "42"}
              data = {
                  "traces": {"resourceSpans": [{"resource": resource, "scopeSpans": [{"spans": [{
                      "traceId": "5b8efff798038103d269b633813fc60c", "spanId": "eee19b7ec3c1b174",
                      "name": "e2e span", "kind": 1,
                      "startTimeUnixNano": now, "endTimeUnixNano": now}]}]}]},
                  "metrics": {"resourceMetrics": [{"resource": resource, "scopeMetrics": [{"metrics": [{
                      "name": "e2e_orders", "gauge": {"dataPoints": [point]}}]}]}]},
                  "logs": {"resourceLogs": [{"resource": resource, "scopeLogs": [{"logRecords": [{
                      "timeUnixNano": now, "body": {"stringValue": "e2e log line"}}]}]}]},
              }
              # The addresses of the Service can lag behind this Pod, so send until all arrived.
              end = time.time() + 240
              while seen != expected and time.time() < end:
                  for signal, body in data.items():
                      request = urllib.request.Request(
                          f"http://opentelemetry-collector:4318/v1/{signal}",
                          json.dumps(body).encode(), {"Content-Type": "application/json"})
                      urllib.request.urlopen(request, timeout=10).read()
                  time.sleep(3)
              assert seen == expected, expected - seen
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 32Mi}
            limits: {cpu: 200m, memory: 128Mi}
"#;
