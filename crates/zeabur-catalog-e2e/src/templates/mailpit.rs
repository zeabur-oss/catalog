//! Test data for mailpit.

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
    // Authentication-required.
    Http {
        service: "mailpit",
        port: 8025,
        path: "/api/v1/messages",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 300)
    .await?;
    // A message sent over SMTP arrives in the inbox.
    ctx.apply::<Job>(SEND).await?;
    ctx.ready(None, "job/e2e-mailpit-send", 300).await?;
    Ok(())
}

/// The Job that sends a message and reads it back with the password.
const SEND: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-mailpit-send}
spec:
  backoffLimit: 0
  activeDeadlineSeconds: 240
  template:
    metadata:
      labels: {templates.zeabur.com/template: mailpit}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 1000
        runAsGroup: 1000
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: send
          image: docker.io/axllent/mailpit:v1.35.1@sha256:1f1a10999bb1ff72519f4d2693b1e08d878dd90f3beeb6abb5ecf1889f960721
          command:
            - sh
            - -ec
            - |
              printf 'From: app@example.test\nTo: user@example.test\nSubject: e2e-mailpit\n\nHello\n' |
                /mailpit sendmail -S mailpit:1025 -f app@example.test user@example.test
              wget -qO- "http://admin:$PASSWORD@mailpit:8025/api/v1/messages" | grep e2e-mailpit
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: mailpit-secrets, key: password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 32Mi}
            limits: {cpu: 200m, memory: 64Mi}
"#;
