//! Test data for keel.

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::batch::v1::Job;

use super::ComponentTest;
use crate::checks::{Context, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    // Rolls on native webhook.
    ctx.apply::<Deployment>(ROLLS_ON_NATIVE_WEBHOOK).await?;
    ctx.ready(None, "deployment/smoke", 180).await?;
    ctx.apply::<Job>(ROLLS_ON_NATIVE_WEBHOOK_2).await?;
    ctx.ready(Some("keel"), "job/webhook", 180).await?;
    ctx.until(Some("catalog-smoke"), "deployment/smoke", 180, |o| {
        typed::<Deployment>(o, |x| {
            x.spec
                .and_then(|spec| spec.template.spec)
                .and_then(|spec| spec.containers.into_iter().next())
                .and_then(|c| c.image)
                .as_deref()
                == Some("registry.k8s.io/pause:3.10")
        })
    })
    .await?;
    ctx.ready(Some("catalog-smoke"), "deployment/smoke", 180)
        .await?;
    Ok(())
}

/// `Deployment` applied for rolls-on-native-webhook.
const ROLLS_ON_NATIVE_WEBHOOK: &str = r"apiVersion: apps/v1
kind: Deployment
metadata:
  name: smoke
  namespace: catalog-smoke
  annotations: {keel.sh/policy: force}
spec:
  selector: {matchLabels: {app: smoke}}
  template:
    metadata: {labels: {app: smoke}}
    spec:
      containers:
        - name: pause
          image: registry.k8s.io/pause:3.9
";

/// `Job` applied for rolls-on-native-webhook.
const ROLLS_ON_NATIVE_WEBHOOK_2: &str = r#"# Retries until Keel has seen the Deployment; a repeated event is a no-op.
# In Keel's namespace: the NetworkPolicy refuses catalog-smoke. A network
# plugin such as K3s's kube-router refuses a new pod's first connections.
apiVersion: batch/v1
kind: Job
metadata: {name: webhook, namespace: keel}
spec:
  template:
    spec:
      restartPolicy: Never
      # Keel's namespace enforces the restricted Pod Security profile.
      securityContext:
        runAsNonRoot: true
        runAsUser: 100
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: curl
          image: curlimages/curl:8.23.0@sha256:3fb7e13e5d179a845c97d78204f3f1064d1907037f26a3ebf91710571151fd93
          securityContext:
            allowPrivilegeEscalation: false
            capabilities: {drop: [ALL]}
          command: [sh, -c]
          args:
            - for i in 1 2 3 4 5 6; do curl -sSf --retry 5 --retry-connrefused -d '{"name":"registry.k8s.io/pause","tag":"3.10"}' http://keel.keel.svc:9300/v1/webhooks/native; sleep 10; done
"#;
