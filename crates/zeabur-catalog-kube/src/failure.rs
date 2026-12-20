//! Why a Helm Job failed, from the Pod it left.
//!
//! helm-controller runs `klipper-helm` in a Job. The Job's condition only says that it ran out of
//! retries; Helm's error exists in the log of its Pods, and Kubernetes removes the Pods and their
//! events soon after. This module reads the newest Pod while it exists and gives it to
//! [`zeabur_catalog_engine::job_failure`], which keeps only a category of the error and, for a
//! field conflict, the object, the managers and the fields.
//!
//! The caller needs the `get` and `list` verbs on `pods` and the `get` verb on `pods/log` in the
//! `kube-system` namespace.

use k8s_openapi::Resource as _;
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::Pod;
use kube::Api;
use kube::api::LogParams;
use kube_core::params::ListParams;
use zeabur_catalog_engine::job_failure::{
    Cause, Conflict, condition, conflict, decide, describe, image_pull_failed, newest,
};
use zeabur_catalog_engine::objects::{CHART_NAMESPACE, HelmChart, HelmChartConfig};
use zeabur_catalog_engine::plan::StepPlan;

use crate::KubeCluster;

/// The most bytes of a Pod's log that are read.
const LOG_BYTES: i64 = 16 * 1024;
/// The most lines of a Pod's log that are read, counted from the end.
const LOG_LINES: i64 = 100;

/// The cause of a failed step, from the Pods of its Job, and the conflict its log names.
async fn cause(pods: &Api<Pod>, job: &str) -> (Cause, Option<Conflict>) {
    let list = pods
        .list(&ListParams::default().labels(&format!("job-name={job}")))
        .await;
    let Ok(list) = list else {
        return (Cause::Unreadable, None);
    };
    let pod = newest(&list.items);
    let log = match pod.filter(|p| !image_pull_failed(p)) {
        Some(pod) => read_log(pods, pod).await,
        None => None,
    };
    let cause = decide(pod, log.as_deref());
    let found = log
        .as_deref()
        .filter(|_| cause == Cause::FieldConflict)
        .and_then(conflict);
    (cause, found)
}

/// The tail of the Pod's log, or `None` when it cannot be read.
async fn read_log(pods: &Api<Pod>, pod: &Pod) -> Option<String> {
    let params = LogParams {
        tail_lines: Some(LOG_LINES),
        limit_bytes: Some(LOG_BYTES),
        ..LogParams::default()
    };
    pods.logs(pod.metadata.name.as_deref()?, &params).await.ok()
}

/// Why the Helm Job of a failed step failed; `None` when the step has no Job to ask.
pub(crate) async fn explain(cluster: &KubeCluster, step: &StepPlan) -> Option<String> {
    let chart = step
        .writes
        .iter()
        .filter_map(|w| w.place.as_ref())
        .find(|p| p.resource.kind == HelmChart::KIND || p.resource.kind == HelmChartConfig::KIND)?
        .name
        .as_str();
    let charts: Api<HelmChart> = Api::namespaced(cluster.client().clone(), CHART_NAMESPACE);
    let name = charts.get_opt(chart).await.ok()??.status?.job_name?;
    let jobs: Api<Job> = Api::namespaced(cluster.client().clone(), CHART_NAMESPACE);
    let pods: Api<Pod> = Api::namespaced(cluster.client().clone(), CHART_NAMESPACE);
    let job = jobs.get_opt(&name).await.ok()?;
    let (reason, at) = job.as_ref().map_or((None, None), condition);
    let (cause, conflict) = cause(&pods, &name).await;
    let why = describe(&name, reason, at, cause);
    Some(conflict.map_or_else(|| why.clone(), |c| format!("{why}: {c}")))
}
