//! Test data for grafana.

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::{Secret, Service};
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
    // Administrator-created.
    ctx.postgres(
        "grafana-db",
        "grafana",
        "SELECT count(*) FROM \"user\" WHERE login = 'admin' AND is_admin",
        "1",
        120,
    )
    .await?;
    // Data sources that the inputs add.
    ctx.apply::<Service>(STORE).await?;
    ctx.apply::<Job>(JOB).await?;
    ctx.ready(None, "job/e2e-datasources", 300).await?;
    Ok(())
}

/// The Secret of a store, applied before the template.
const SETUP: &str = r"apiVersion: v1
kind: Secret
metadata: {name: e2e-STORE-auth}
stringData: {password: e2e-store}
";

/// The address of the store that the Job plays.
const STORE: &str = r"apiVersion: v1
kind: Service
metadata: {name: e2e-victoriametrics}
spec:
  selector: {app: e2e-datasources}
  ports: [{name: http, port: 8428}]
";

/// The Job that finds each data source in Grafana, and answers one query as the store to see the
/// password that Grafana sends.
const JOB: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-datasources}
spec:
  backoffLimit: 3
  template:
    metadata:
      labels: {app: e2e-datasources, templates.zeabur.com/template: grafana}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext: {runAsNonRoot: true, runAsUser: 1000, seccompProfile: {type: RuntimeDefault}}
      containers:
        - name: check
          image: curlimages/curl:8.24.0@sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c
          command: [sh, -c]
          args:
            - |
              url=http://grafana:3000/api/datasources
              for uid in prometheus victoriametrics loki tempo victoriatraces; do
                answer=$(curl -sf -u "admin:$PASSWORD" "$url/uid/$uid") || { echo "$uid is missing"; exit 1; }
                case "$answer" in *"http://e2e-$uid:"*) echo "$uid is there" ;; *) echo "$answer"; exit 1 ;; esac
              done
              cat > /tmp/store <<'EOF'
              while read -r line && [ "$line" != "$(printf '\r')" ]; do echo "$line"; done >> /tmp/request
              printf 'HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}'
              EOF
              nc -lk -p 8428 -e sh /tmp/store &
              for _ in $(seq 30); do
                curl -s -m 5 -u "admin:$PASSWORD" "$url/proxy/uid/victoriametrics/api/v1/labels"
                grep -q "Basic $(printf admin:e2e-store | base64)" /tmp/request && exit 0
                sleep 2
              done
              cat /tmp/request
              exit 1
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: grafana-secrets, key: admin-password}
          volumeMounts: [{name: tmp, mountPath: /tmp}]
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
      volumes: [{name: tmp, emptyDir: {}}]
"#;
