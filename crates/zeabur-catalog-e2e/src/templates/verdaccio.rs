//! Test data for verdaccio.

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
    ctx.apply::<Job>(PUBLISH).await?;
    ctx.ready(None, "job/e2e-verdaccio-publish", 300).await?;
    Ok(())
}

/// The Job that publishes a package and installs it, and only with the password.
const PUBLISH: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-verdaccio-publish}
spec:
  backoffLimit: 3
  activeDeadlineSeconds: 240
  template:
    metadata:
      labels: {templates.zeabur.com/template: verdaccio}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 10001
        runAsGroup: 10001
        fsGroup: 10001
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: npm
          image: docker.io/verdaccio/verdaccio:6.11.5@sha256:f403915a0c8b3e943cb81ca590c265baf6b5ca016d8e83233b7f53a66a99423b
          workingDir: /work
          command:
            - sh
            - -ec
            - |
              export HOME=/work
              # Nobody can sign up.
              node -e '
                fetch("http://verdaccio:4873/-/user/org.couchdb.user:stranger", {
                  method: "PUT",
                  headers: {"content-type": "application/json"},
                  body: JSON.stringify({name: "stranger", password: "a-password"}),
                }).then((r) => { console.log("sign-up:", r.status); process.exit(r.status === 409 ? 0 : 1); })'
              mkdir package project
              echo '{"name": "@e2e/hello", "version": "1.0.0", "main": "index.js"}' > package/package.json
              echo 'console.log("installed")' > package/index.js
              echo 'registry=http://verdaccio:4873/' > .npmrc
              if (cd package && npm publish); then
                echo "published without the password"
                exit 1
              fi
              echo "//verdaccio:4873/:_auth=$(printf 'admin:%s' "$PASSWORD" | base64 -w0)" >> .npmrc
              (cd package && npm publish)
              node -e '
                fetch("http://verdaccio:4873/@e2e%2fhello").then((r) => {
                  console.log("anonymous read:", r.status);
                  process.exit([401, 403].includes(r.status) ? 0 : 1);
                })'
              cd project
              npm install @e2e/hello
              node -e 'require("@e2e/hello")' | grep installed
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: verdaccio-secrets, key: password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 50m, memory: 128Mi}
            limits: {cpu: "1", memory: 512Mi}
          volumeMounts:
            - {name: work, mountPath: /work}
            - {name: tmp, mountPath: /tmp}
      volumes:
        - name: work
          emptyDir: {}
        - name: tmp
          emptyDir: {}
"#;
