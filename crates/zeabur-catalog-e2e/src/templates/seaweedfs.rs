//! Test data for seaweedfs.

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::networking::v1::NetworkPolicy;

use super::TemplateTest;
use crate::checks::{Context, Http, condition};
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
    // Seaweed-ready.
    ctx.until(None, "seaweeds.seaweed.seaweedfs.com/files", 600, |o| {
        condition(o, "Ready")
    })
    .await?;
    // S3-ready.
    ctx.ready(None, "deployment/files-s3", 300).await?;
    // S3-requires-a-key.
    Http {
        service: "files-s3",
        port: 8333,
        path: "/",
        post: None,
        status: 403,
        contains: "AccessDenied",
    }
    .check(ctx, 60)
    .await?;
    for phase in ["write", "offline", "read"] {
        // Block only the probe. The operator and storage keep running.
        if phase != "write" {
            let egress = if phase == "offline" { "[]" } else { "[{}]" };
            ctx.apply::<NetworkPolicy>(&POLICY.replace("EGRESS", egress))
                .await?;
        }
        ctx.apply::<Job>(&OBJECT.replace("PHASE", phase)).await?;
        ctx.ready(None, &format!("job/e2e-object-{phase}"), 240)
            .await?;
    }
    Ok(())
}

const POLICY: &str = r"apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata: {name: e2e-s3}
spec:
  podSelector: {matchLabels: {app: e2e-s3}}
  policyTypes: [Egress]
  egress: EGRESS
";

const OBJECT: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-object-PHASE}
spec:
  activeDeadlineSeconds: 210
  backoffLimit: 3
  template:
    metadata:
      labels: {app: e2e-s3, templates.zeabur.com/template: seaweedfs}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext: {runAsNonRoot: true, runAsUser: 1000, seccompProfile: {type: RuntimeDefault}}
      containers:
        - name: s3
          image: curlimages/curl:8.24.0@sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c
          command: [sh, -ec]
          args:
            - |
              s3() {
                curl -sS -m 15 --aws-sigv4 aws:amz:us-east-1:s3 -u "$ID:$KEY" "$@"
              }
              bucket=http://files-s3:8333/catalog
              file="$bucket/checkout"
              if [ PHASE = offline ]; then
                status=0
                s3 "http://$FILES_S3_SERVICE_HOST:8333/catalog/checkout" || status=$?
                test "$status" = 28
                exit
              fi
              if [ PHASE = write ]; then
                s3 -f -X PUT "$bucket"
                test "$(s3 -o /dev/null -w '%{http_code}' "$bucket/$HOSTNAME")" = 404
                s3 -f -X PUT -d 'catalog-order' "$file"
              fi
              test "$(s3 -f "$file")" = catalog-order
              test "$(curl -sS -m 10 -o /dev/null -w '%{http_code}' "$file")" = 403
          env:
            - name: ID
              valueFrom:
                secretKeyRef: {name: seaweedfs-secrets, key: access-key}
            - name: KEY
              valueFrom:
                secretKeyRef: {name: seaweedfs-secrets, key: secret-key}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
