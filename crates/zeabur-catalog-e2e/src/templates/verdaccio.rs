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
              export HOME=/work npm_config_registry=http://verdaccio:4873/ npm_config_audit=false
              export npm_config_fetch_retries=1 npm_config_fetch_timeout=15000
              test "$(npm config get registry)" = http://verdaccio:4873/
              # Nobody can sign up.
              node -e '
                fetch("http://verdaccio:4873/-/user/org.couchdb.user:stranger", {
                  method: "PUT", signal: AbortSignal.timeout(10000),
                  headers: {"content-type": "application/json"},
                  body: JSON.stringify({name: "stranger", password: "a-password"}),
                }).then((r) => { console.log("sign-up:", r.status); process.exit(r.status === 409 ? 0 : 1); })'
              mkdir package original project
              echo '{"name": "@e2e/hello", "version": "1.0.0", "main": "index.js"}' > package/package.json
              echo 'module.exports = "catalog-first"' > package/index.js
              echo "//verdaccio:4873/:_auth=$(printf 'admin:%s' "$PASSWORD" | base64 -w0)" > .npmrc
              if ! npm view @e2e/hello@1.0.0 version >view.log 2>&1; then
                grep -F E404 view.log
                (cd package && npm publish)
              fi
              (cd original && npm install --ignore-scripts @e2e/hello@1.0.0)
              if grep -q E404 view.log; then cmp package/index.js original/node_modules/@e2e/hello/index.js; fi
              node -e '
                const assert = require("node:assert/strict");
                const url = "http://verdaccio:4873/@e2e%2fhello";
                (async () => {
                  for (const method of ["GET", "PUT"]) {
                    const r = await fetch(url, {method, signal: AbortSignal.timeout(10000),
                      headers: {"content-type":"application/json"}, body: method === "PUT" ? "{}" : undefined});
                    assert([401, 403].includes(r.status), method + ": " + r.status);
                  }
                })()'
              echo 'module.exports = "replacement"' > package/index.js
              # With --force, npm leaves the check to the registry.
              if (cd package && npm publish --force) >duplicate.log 2>&1; then exit 1; fi
              grep -E 'E409|EPUBLISHCONFLICT|409 Conflict' duplicate.log || { cat duplicate.log; exit 1; }
              cd project
              npm install --ignore-scripts --cache=/work/read-cache @e2e/hello@1.0.0
              cmp ../original/node_modules/@e2e/hello/index.js node_modules/@e2e/hello/index.js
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
