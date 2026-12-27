//! Test data for openlist.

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
    for phase in ["first", "again"] {
        if phase == "again" {
            ctx.restart_member("openlist-0").await?;
        }
        Http {
            service: "openlist",
            port: 5244,
            path: "/",
            post: None,
            status: 200,
            contains: "<html",
        }
        .check(ctx, 120)
        .await?;
        ctx.apply::<Job>(&LOGIN.replace("PHASE", phase)).await?;
        ctx.ready(None, &format!("job/login-{phase}"), 240).await?;
    }
    Ok(())
}

const LOGIN: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: login-PHASE}
spec:
  activeDeadlineSeconds: 210
  backoffLimit: 3
  template:
    metadata:
      labels: {templates.zeabur.com/template: openlist}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext: {runAsNonRoot: true, runAsUser: 1000, seccompProfile: {type: RuntimeDefault}}
      containers:
        - name: login
          image: curlimages/curl:8.24.0@sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c
          command: [sh, -ec]
          args:
            - |
              result=$(curl -fsS -m 10 -H 'Content-Type: application/json' \
                -d "{\"username\":\"admin\",\"password\":\"$PASSWORD\"}" http://openlist:5244/api/auth/login)
              echo "$result" | grep -Eq '"token":[[:space:]]*"[^"]+"' || { echo "$result"; exit 1; }
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: openlist-secrets, key: admin-password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
