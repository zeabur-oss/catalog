//! Test data for mongodb.

use k8s_openapi::api::batch::v1::Job;

use super::TemplateTest;
use crate::checks::{Context, field};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        timeout: 1200,
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Exercises the installed template.
async fn check(ctx: &mut Context<'_>) -> Result {
    // Database-ready.
    ctx.until(
        None,
        "perconaservermongodbs.psmdb.percona.com/mongodb",
        1200,
        |o| field(o, "/status/state", "ready"),
    )
    .await?;
    // Updates-on.
    ctx.until(
        None,
        "perconaservermongodbs.psmdb.percona.com/mongodb",
        60,
        |o| field(o, "/spec/upgradeOptions/apply", "8.0-recommended"),
    )
    .await?;
    // Use the application user to write and read a document.
    ctx.ready(None, "secret/mongodb-custom-user-secret", 120)
        .await?;
    ctx.apply::<Job>(PROBE).await?;
    ctx.ready(None, "job/mongodb-answers", 600).await?;
    Ok(())
}

/// The Job that exercises the running database.
const PROBE: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: mongodb-answers}
spec:
  backoffLimit: 0
  activeDeadlineSeconds: 1200
  template:
    metadata:
      labels: {templates.zeabur.com/template: mongodb}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 1001
        runAsGroup: 1001
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: mongosh
          image: docker.io/percona/percona-server-mongodb:8.0.32-14@sha256:5ba5f240d2dc98bc6236ab1d79c0862c4b62dba9d98cd0ffdf716c30473d2d11
          env:
            - {name: HOME, value: /tmp}
            - name: PASSWORD
              valueFrom: {secretKeyRef: {name: mongodb-custom-user-secret, key: app}}
          command: [bash, -c]
          args:
            - |
              got=$(mongosh --quiet "mongodb://mongodb-rs0:27017/app?replicaSet=rs0&authSource=app" \
                -u app -p "$PASSWORD" \
                --eval 'db.smoke.insertOne({ok: 1}); print(db.smoke.countDocuments({ok: 1}))') &&
                [ "$got" -ge 1 ]
          securityContext:
            allowPrivilegeEscalation: false
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 50m, memory: 128Mi}
            limits: {memory: 256Mi}
"#;
