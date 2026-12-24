//! Test data for rabbitmq.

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
    // The management API needs the password.
    Http {
        service: "rabbitmq",
        port: 15672,
        path: "/api/overview",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 300)
    .await?;
    // Messages go through a queue over AMQP, and only with the password.
    ctx.apply::<Job>(MESSAGES).await?;
    ctx.ready(None, "job/e2e-rabbitmq-messages", 600).await?;
    Ok(())
}

/// The Job that sends messages and receives them.
const MESSAGES: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-rabbitmq-messages}
spec:
  backoffLimit: 3
  activeDeadlineSeconds: 540
  template:
    metadata:
      labels: {templates.zeabur.com/template: rabbitmq}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        # Only this user can read the jar of the image.
        runAsUser: 2000
        runAsGroup: 2000
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: perf-test
          image: docker.io/pivotalrabbitmq/perf-test:2.26.0@sha256:2d371331163b50dbc23372b90c4065a13e0d255d30771b94a2aa5a4efb74c598
          command:
            - sh
            - -c
            - |
              run() {
                java -jar /perf_test/perf-test.jar --uri "$1" --queue e2e --flag persistent \
                  --auto-delete false --producers 1 --consumers 1 --pmessages 10 --cmessages 10 --time 60 2>&1
              }
              denied=$(run amqp://guest:guest@rabbitmq:5672)
              case "$denied" in *ACCESS_REFUSED*) ;; *) echo "$denied"; exit 1 ;; esac
              answer=$(run "amqp://admin:$PASSWORD@rabbitmq:5672")
              echo "$answer"
              case "$answer" in *"Consumer reached message limit"*) ;; *) exit 1 ;; esac
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: rabbitmq-secrets, key: password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 100m, memory: 128Mi}
            limits: {cpu: "1", memory: 512Mi}
          volumeMounts:
            - {name: tmp, mountPath: /tmp}
      volumes:
        - name: tmp
          emptyDir: {}
"#;
