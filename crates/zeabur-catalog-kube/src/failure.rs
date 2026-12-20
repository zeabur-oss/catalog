//! Why a Helm Job failed, from the Pod it left.
//!
//! helm-controller runs `klipper-helm` in a Job. The Job's condition only says that it ran out of
//! retries; Helm's error exists in the log of its Pods, and Kubernetes removes the Pods and their
//! events soon after. This module reads the newest Pod while it exists and keeps only a category
//! of the error, never log lines.
//!
//! The caller needs the `get` and `list` verbs on `pods` and the `get` verb on `pods/log` in the
//! `kube-system` namespace.

use k8s_openapi::Resource as _;
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::jiff::Timestamp;
use kube::Api;
use kube::api::LogParams;
use kube_core::params::ListParams;
use zeabur_catalog_engine::objects::{CHART_NAMESPACE, HelmChart, HelmChartConfig};
use zeabur_catalog_engine::plan::StepPlan;

use crate::KubeCluster;

/// The most bytes of a Pod's log that are read.
const LOG_BYTES: i64 = 16 * 1024;
/// The most lines of a Pod's log that are read, counted from the end.
const LOG_LINES: i64 = 100;

/// What went wrong, in the terms of the error Helm reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    /// Another field manager owns a field that the release writes (server-side apply conflict).
    FieldConflict,
    /// Helm waited for the release and the time ran out.
    Timeout,
    /// The chart or its version is not in the repository.
    ChartNotFound,
    /// The Pod could not pull its image.
    ImagePull,
    /// Helm failed for another reason; reinstalling shows it.
    Other,
    /// No Pod of the Job remains.
    Gone,
    /// The Pod or its log cannot be read, for example without the right to list Pods.
    Unreadable,
}

impl Cause {
    const fn text(self) -> &'static str {
        match self {
            Self::FieldConflict => {
                "Helm could not write an object because another field manager owns a field of it"
            }
            Self::Timeout => "Helm timed out while it waited for the release",
            Self::ChartNotFound => "the chart or its version was not found in the repository",
            Self::ImagePull => "the Job's image could not be pulled",
            Self::Other => "Helm failed for another reason; reinstalling shows the error again",
            Self::Unreadable => {
                "the Pod of the Job cannot be read; check the access to pods and pods/log \
                 in kube-system"
            }
            Self::Gone => {
                "the original cause is no longer available because no Pod of the Job remains; \
                 reinstalling shows it again"
            }
        }
    }
}

/// Maps the tail of a Helm log to a cause.
///
/// The markers are Helm's own error texts:
/// - `conflict with "<manager>": <path>` is the conflict error of structured-merge-diff
///   (`merge/conflict.go`), which kube-apiserver returns for a server-side apply.
/// - `context deadline exceeded` comes from the context that Helm's `pkg/kube/wait.go` creates with
///   the release timeout. `timed out waiting for the condition` is the older apimachinery wait
///   error.
/// - `no chart version found for <name>-<version>` and `no chart name found` are the errors of
///   Helm's `pkg/repo/index.go`; `chart "<name>" matching <version> not found in <repo> index` is
///   the error of `pkg/downloader/chart_downloader.go`.
pub(crate) fn classify(log: &str) -> Cause {
    if log.contains("conflict with \"") {
        Cause::FieldConflict
    } else if log.contains("context deadline exceeded")
        || log.contains("timed out waiting for the condition")
    {
        Cause::Timeout
    } else if log.contains("no chart version found")
        || log.contains("no chart name found")
        || (log.contains("not found in") && log.contains("index"))
    {
        Cause::ChartNotFound
    } else {
        Cause::Other
    }
}

/// Whether a container of the Pod waits on its image.
fn image_pull_failed(pod: &Pod) -> bool {
    pod.status
        .iter()
        .flat_map(|s| s.container_statuses.iter().flatten())
        .filter_map(|c| c.state.as_ref()?.waiting.as_ref()?.reason.as_deref())
        .any(|reason| matches!(reason, "ErrImagePull" | "ImagePullBackOff"))
}

/// The newest failed Pod, or else the newest Pod.
fn newest(pods: &[Pod]) -> Option<&Pod> {
    let failed =
        |pod: &&Pod| pod.status.as_ref().and_then(|s| s.phase.as_deref()) == Some("Failed");
    let created = |pod: &&Pod| pod.metadata.creation_timestamp.as_ref().map(|t| t.0);
    pods.iter()
        .filter(failed)
        .max_by_key(created)
        .or_else(|| pods.iter().max_by_key(created))
}

/// The cause of a failed step, from the Pods of its Job.
async fn cause(pods: &Api<Pod>, job: &str) -> Cause {
    let list = pods
        .list(&ListParams::default().labels(&format!("job-name={job}")))
        .await;
    let Ok(list) = list else {
        return Cause::Unreadable;
    };
    let pod = newest(&list.items);
    let log = match pod.filter(|p| !image_pull_failed(p)) {
        Some(pod) => read_log(pods, pod).await,
        None => None,
    };
    decide(pod, log.as_deref())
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

/// The cause from the newest Pod, if any, and the tail of its log, if it could be read. A Pod
/// whose log cannot be read is unreadable, not gone.
fn decide(pod: Option<&Pod>, log: Option<&str>) -> Cause {
    match (pod, log) {
        (None, _) => Cause::Gone,
        (Some(pod), _) if image_pull_failed(pod) => Cause::ImagePull,
        (Some(_), log) => log.map_or(Cause::Unreadable, classify),
    }
}

/// What the Job's `Failed` condition says: its reason and when it turned `True`.
fn condition(job: &Job) -> (Option<&str>, Option<Timestamp>) {
    job.status
        .iter()
        .flat_map(|s| s.conditions.iter().flatten())
        .find(|c| c.type_ == "Failed" && c.status == "True")
        .map_or((None, None), |c| {
            (
                c.reason.as_deref(),
                c.last_transition_time.as_ref().map(|t| t.0),
            )
        })
}

/// The sentence that tells why a Job failed.
pub(crate) fn describe(
    job: &str,
    reason: Option<&str>,
    at: Option<Timestamp>,
    cause: Cause,
) -> String {
    let reason = reason.map_or_else(String::new, |r| format!(" ({r})"));
    let at = at.map_or_else(String::new, |t| format!(" at {t}"));
    format!("Helm Job {job} failed{reason}{at}: {}", cause.text())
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
    Some(describe(&name, reason, at, cause(&pods, &name).await))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The apiserver's conflict text, as structured-merge-diff formats it.
    const CONFLICT: &str = "Error: INSTALLATION FAILED: Apply failed with 1 conflict: conflict with \"kubectl-client-side-apply\" using apiextensions.k8s.io/v1: .spec.versions";
    /// Helm's `pkg/repo/index.go`.
    const NO_VERSION: &str = "Error: INSTALLATION FAILED: no chart version found for velero-99.0.0";
    /// Helm's `pkg/downloader/chart_downloader.go`.
    const NOT_IN_INDEX: &str = "Error: chart \"velero\" matching 99.0.0 not found in vmware-tanzu index. (try 'helm repo update')";
    /// The error of a context from `pkg/kube/wait.go`.
    const TIMEOUT: &str = "Error: INSTALLATION FAILED: context deadline exceeded";

    #[test]
    fn classifies_the_errors_helm_reports() {
        assert_eq!(classify(CONFLICT), Cause::FieldConflict);
        assert_eq!(classify(NO_VERSION), Cause::ChartNotFound);
        assert_eq!(classify(NOT_IN_INDEX), Cause::ChartNotFound);
        assert_eq!(classify(TIMEOUT), Cause::Timeout);
        assert_eq!(
            classify("Error: rendered manifests contain a resource"),
            Cause::Other
        );
    }

    fn pod(json: &str) -> Pod {
        serde_json::from_str(json).unwrap_or_default()
    }

    #[test]
    fn a_waiting_image_is_an_image_pull_failure() {
        let waiting = pod(r#"{"status": {"containerStatuses": [{
            "name": "helm", "image": "x", "imageID": "", "ready": false, "restartCount": 0,
            "state": {"waiting": {"reason": "ImagePullBackOff"}}
        }]}}"#);
        assert!(image_pull_failed(&waiting));
        assert!(!image_pull_failed(&pod(r"{}")));
    }

    #[test]
    fn the_newest_failed_pod_wins() {
        let pods = [
            pod(
                r#"{"metadata": {"name": "old", "creationTimestamp": "2026-01-01T00:00:00Z"},
                "status": {"phase": "Failed"}}"#,
            ),
            pod(
                r#"{"metadata": {"name": "new", "creationTimestamp": "2026-01-02T00:00:00Z"},
                "status": {"phase": "Failed"}}"#,
            ),
            pod(
                r#"{"metadata": {"name": "retry", "creationTimestamp": "2026-01-03T00:00:00Z"},
                "status": {"phase": "Running"}}"#,
            ),
        ];
        assert_eq!(
            newest(&pods).and_then(|p| p.metadata.name.as_deref()),
            Some("new")
        );
    }

    #[test]
    fn a_retained_pod_gives_the_cause_from_its_log() {
        let failed = pod(r#"{"status": {"phase": "Failed"}}"#);
        assert_eq!(decide(Some(&failed), Some(CONFLICT)), Cause::FieldConflict);
        assert_eq!(decide(Some(&failed), None), Cause::Unreadable);
        let waiting = pod(r#"{"status": {"containerStatuses": [{
            "name": "helm", "image": "x", "imageID": "", "ready": false, "restartCount": 0,
            "state": {"waiting": {"reason": "ErrImagePull"}}
        }]}}"#);
        assert_eq!(decide(Some(&waiting), None), Cause::ImagePull);
    }

    #[test]
    fn a_pod_that_is_gone_says_the_cause_is_unavailable() {
        assert!(newest(&[]).is_none());
        assert_eq!(decide(None, None), Cause::Gone);
    }

    #[test]
    fn the_reason_names_the_job_and_the_cause() {
        let at = "2026-01-02T03:04:05Z".parse().ok();
        let kept = describe(
            "helm-install-velero",
            Some("BackoffLimitExceeded"),
            at,
            Cause::FieldConflict,
        );
        assert!(kept.contains("helm-install-velero"));
        assert!(kept.contains("BackoffLimitExceeded"));
        assert!(kept.contains("2026-01-02T03:04:05Z"));
        assert!(kept.contains("another field manager"));
        let gone = describe("helm-install-velero", None, None, Cause::Gone);
        assert!(gone.contains("no longer available"));
        assert!(gone.contains("reinstalling"));
    }
}
