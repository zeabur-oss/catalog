//! Test data for moco.

use k8s_openapi::api::batch::v1::CronJob;

use super::ComponentTest;
use crate::checks::{Context, condition, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        security: "restricted",
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.apply_custom(BACKUP_POLICY).await?;
    // One instance.
    ctx.apply_custom(ONE_INSTANCE_2).await?;
    ctx.until(
        Some("catalog-smoke"),
        "mysqlclusters.moco.cybozu.com/smoke",
        600,
        |o| condition(o, "Healthy"),
    )
    .await?;
    ctx.until(
        Some("catalog-smoke"),
        "cronjob/moco-backup-smoke",
        120,
        |o| typed::<CronJob>(o, |job| waits_first(&job).is_some()),
    )
    .await
}

/// Whether the `backup-wait` release selects the Pods of this backup. It reads the same labels,
/// argument and absence of init containers.
fn waits_first(job: &CronJob) -> Option<()> {
    let pod = &job.spec.as_ref()?.job_template.spec.as_ref()?.template;
    let labels = pod.metadata.as_ref()?.labels.as_ref()?;
    let label = |key: &str, value: &str| labels.get(key).is_some_and(|v| v == value);
    let spec = pod.spec.as_ref()?;
    let backs_up = spec.containers.first()?.args.as_ref()?.first()? == "backup";
    (label("app.kubernetes.io/name", "mysql-backup")
        && label("app.kubernetes.io/created-by", "moco")
        && label("app.kubernetes.io/instance", "smoke")
        && backs_up
        && spec.init_containers.is_none())
    .then_some(())
}

/// A `BackupPolicy` that never runs during the test.
const BACKUP_POLICY: &str = r"apiVersion: moco.cybozu.com/v1beta2
kind: BackupPolicy
metadata: {name: yearly, namespace: catalog-smoke}
spec:
  schedule: 0 0 1 1 *
  jobConfig:
    serviceAccountName: default
    bucketConfig: {bucketName: unused}
    workVolume: {emptyDir: {}}
";

/// `MySQLCluster` applied for one-instance.
const ONE_INSTANCE_2: &str = r"apiVersion: moco.cybozu.com/v1beta2
kind: MySQLCluster
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  replicas: 1
  backupPolicyName: yearly
  podTemplate:
    spec:
      securityContext:
        runAsNonRoot: true
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: mysqld
          image: ghcr.io/cybozu-go/moco/mysql:8.4.13.1
          securityContext:
            runAsUser: 10000
            runAsGroup: 10000
            allowPrivilegeEscalation: false
            capabilities: {drop: [ALL]}
    overwriteContainers:
      - name: agent
        securityContext: &system
          runAsUser: 10000
          runAsGroup: 10000
          allowPrivilegeEscalation: false
          capabilities: {drop: [ALL]}
      - name: moco-init
        securityContext: *system
      - name: copy-moco-init
        securityContext: *system
      - name: slow-log
        securityContext: *system
  volumeClaimTemplates:
    - metadata: {name: mysql-data}
      spec:
        accessModes: [ReadWriteOnce]
        resources: {requests: {storage: 1Gi}}
";
