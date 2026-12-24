//! Test data for gotenberg.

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
    ctx.apply::<Job>(CONVERT).await?;
    ctx.ready(None, "job/e2e-gotenberg-convert", 300).await?;
    Ok(())
}

/// The Job that converts a document with each engine, and only with the password.
const CONVERT: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-gotenberg-convert}
spec:
  backoffLimit: 3
  activeDeadlineSeconds: 240
  template:
    metadata:
      labels: {templates.zeabur.com/template: gotenberg}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 100
        runAsGroup: 101
        fsGroup: 101
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: curl
          image: curlimages/curl:8.24.0@sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c
          workingDir: /tmp
          command:
            - sh
            - -ec
            - |
              echo '<h1>Hello</h1>' > index.html
              echo 'Hello' > letter.txt
              convert() {
                curl -sS -o "$1" -w '%{http_code}' "http://gotenberg:3000/forms/$2" --form "files=@$3" $4
              }
              status=$(convert denied chromium/convert/html index.html)
              echo "without the password: $status"
              [ "$status" = 401 ]
              for run in "html.pdf chromium/convert/html index.html" "letter.pdf libreoffice/convert letter.txt"; do
                set -- $run
                status=$(convert "$1" "$2" "$3" "-ugotenberg:$PASSWORD")
                echo "$2: $status"
                [ "$status" = 200 ]
                [ "$(head -c 5 "$1")" = %PDF- ]
              done
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: gotenberg-secrets, key: password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
          volumeMounts:
            - {name: tmp, mountPath: /tmp}
      volumes:
        - name: tmp
          emptyDir: {}
"#;
