//! Test data for dragonfly.

use k8s_openapi::api::batch::v1::Job;

use super::TemplateTest;
use crate::checks::{Context, field};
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
    // Dragonfly-ready.
    ctx.until(None, "dragonflies.dragonflydb.io/dragonfly", 600, |o| {
        field(o, "/status/phase", "Ready")
    })
    .await?;
    // Check authentication and the NetworkPolicy from a template Pod.
    ctx.apply::<Job>(PROBE).await?;
    ctx.ready(None, "job/e2e-redis-ping", 300).await?;
    Ok(())
}

/// The Job that exercises the running database.
const PROBE: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-redis-ping}
spec:
  backoffLimit: 0
  activeDeadlineSeconds: 900
  template:
    metadata:
      # e2e refuses any pod in the namespace without the template label.
      labels: {templates.zeabur.com/template: dragonfly}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 999
        runAsGroup: 999
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: redis-cli
          image: docker.dragonflydb.io/dragonflydb/dragonfly:v2.2.0@sha256:563b19c32763003629516770f6123fbd04b18eaa4946d24f51394a9239652dfa
          command:
            - sh
            - -c
            - |
              denied=$(redis-cli -h dragonfly -p 6379 PING 2>&1 || true)
              echo "without the password: $denied"
              case "$denied" in *NOAUTH*) ;; *) exit 1 ;; esac
              answer=$(REDISCLI_AUTH="$PASSWORD" redis-cli -h dragonfly -p 6379 PING 2>&1 || true)
              echo "with the password: $answer"
              [ "$answer" = PONG ] || exit 1
              # laddr is the member's address of this connection: its Pod IP.
              ip=$(REDISCLI_AUTH="$PASSWORD" redis-cli -h dragonfly -p 6379 CLIENT LIST |
                sed -n 's/.* laddr=\([0-9.]*\):.*/\1/p' | head -n 1)
              echo "member: $ip"
              [ -n "$ip" ] || exit 1
              # kind's kindnet enforces NetworkPolicy, which drops this pod's
              # packets to the admin port, so the connection times out.
              status=0
              timeout 10 redis-cli -h "$ip" -p 9999 PING || status=$?
              echo "admin port: exit $status"
              [ "$status" = 124 ]
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: dragonfly-auth, key: password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 64Mi}
"#;
