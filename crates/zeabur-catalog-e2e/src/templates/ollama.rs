//! Test data for ollama.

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
    // Ollama-ready.
    Http {
        service: "ollama",
        port: 11434,
        path: "/api/tags",
        post: None,
        status: 200,
        contains: "\"models\":[]",
    }
    .check(ctx, 600)
    .await?;
    for allowed in ["true", "false"] {
        ctx.apply::<Job>(&CLIENT.replace("ALLOWED", allowed))
            .await?;
        ctx.ready(None, &format!("job/client-{allowed}"), 120)
            .await?;
    }
    Ok(())
}

const CLIENT: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: client-ALLOWED}
spec:
  activeDeadlineSeconds: 90
  backoffLimit: 2
  template:
    metadata:
      labels:
        templates.zeabur.com/template: ollama
        templates.zeabur.com/ollama-client: "ALLOWED"
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext: {runAsNonRoot: true, runAsUser: 1000, seccompProfile: {type: RuntimeDefault}}
      containers:
        - name: client
          image: curlimages/curl:8.24.0@sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c
          command: [sh, -ec]
          args:
            - |
              status=0
              answer=$(curl -fsS -m 10 http://ollama:11434/api/tags) || status=$?
              if [ ALLOWED = true ]; then
                test "$status" = 0
                echo "$answer" | grep -F '"models":[]'
              else
                test "$status" = 28
              fi
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
