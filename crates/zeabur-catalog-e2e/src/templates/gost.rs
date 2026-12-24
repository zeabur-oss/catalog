//! Test data for gost.

use k8s_openapi::api::batch::v1::Job;

use super::TemplateTest;
use crate::checks::Context;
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
    ctx.apply::<Job>(PROBE).await?;
    ctx.ready(None, "job/e2e-proxy", 300).await?;
    Ok(())
}

/// Reaches the HTTPS port of the API server through each proxy, with and without the password.
const PROBE: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-proxy}
spec:
  backoffLimit: 3
  activeDeadlineSeconds: 240
  template:
    metadata:
      # e2e refuses any pod in the namespace without the template label.
      labels: {templates.zeabur.com/template: gost}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 65534
        runAsGroup: 65534
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: curl
          image: docker.io/curlimages/curl:8.24.0@sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c
          command:
            - sh
            - -c
            - |
              through() { curl -ks -m 20 -o /dev/null -x "$1" https://kubernetes.default.svc/livez; }
              for proxy in http://%gost:8080 socks5h://%gost:1080; do
                through "$(echo "$proxy" | sed "s/%/proxy:$PASSWORD@/")" || { echo "$proxy: refused the password"; exit 1; }
                if through "$(echo "$proxy" | sed "s/%//")"; then echo "$proxy: open without a password"; exit 1; fi
                if through "$(echo "$proxy" | sed "s/%/proxy:wrong@/")"; then echo "$proxy: open with a wrong password"; exit 1; fi
              done
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: gost-secrets, key: password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
