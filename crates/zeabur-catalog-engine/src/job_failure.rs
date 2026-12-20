//! Why a Helm install Job failed, from the Pod it left.
//!
//! helm-controller runs `klipper-helm` in a Job. The Job's condition only says that it ran out of
//! retries; Helm's error exists in the log of its Pods, and Kubernetes removes the Pods and their
//! events soon after. The caller reads the newest Pod while it exists and passes it here, which
//! keeps a category of the error and never a log line. For a field conflict it also keeps the
//! object, the other field managers and their fields, so a person can take them over. This module
//! reads nothing itself.

use std::fmt;

use k8s_openapi::Resource as _;
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::jiff::Timestamp;

use crate::objects::HelmChart;
use crate::plan::{Place, StepPlan};

/// What went wrong, in the terms of the error Helm reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Cause {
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
#[must_use]
pub fn classify(log: &str) -> Cause {
    if log.contains("conflict with \"") || log.contains("conflicts with \"") {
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

/// An object that Helm could not write because other field managers own fields of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// The object's kind, such as `CustomResourceDefinition`.
    pub kind: String,
    /// Its namespace; `None` for a cluster-scoped object.
    pub namespace: Option<String>,
    /// Its name.
    pub name: String,
    /// The fields other managers own, in the order of the error.
    pub fields: Vec<ConflictField>,
}

/// One field of a [`Conflict`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictField {
    /// The field, as kube-apiserver names it, such as `.spec.versions`.
    pub field: String,
    /// The field manager that owns it, such as `velero-cli`.
    pub manager: String,
}

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ", self.kind)?;
        if let Some(namespace) = &self.namespace {
            write!(f, "{namespace}/")?;
        }
        write!(f, "{}:", self.name)?;
        for (i, c) in self.fields.iter().enumerate() {
            let comma = if i == 0 { "" } else { "," };
            write!(f, "{comma} {} ({})", c.field, c.manager)?;
        }
        Ok(())
    }
}

/// The last conflict of a server-side apply in the tail of a Helm log.
///
/// Helm wraps the conflict of an apply as `conflict occurred while applying object
/// <namespace>/<name> <group>/<version>, Kind=<kind>: <error>` (`patchResourceServerSide` in
/// Helm's `pkg/kube/client.go`); `installCRDs` in `pkg/action/install.go` puts
/// `failed to install CRD <file>: ` before it. kube-apiserver words the error
/// (`getConflictMessage` and `printManager` in apimachinery's
/// `pkg/util/managedfields/internal/conflict.go`, after structured-merge-diff's
/// `merge/conflict.go`):
///
/// - one field: `Apply failed with 1 conflict: conflict with "<manager>"[ with subresource
///   "<name>"][ using <apiVersion>[ at <time>]]: <path>`;
/// - more: `Apply failed with <n> conflicts: ` and, for each manager in order, a line `conflicts
///   with "<manager>"…:` and a line `- <path>` for each field.
///
/// `None` when the log has no such conflict.
#[must_use]
pub fn conflict(log: &str) -> Option<Conflict> {
    const OBJECT: &str = "conflict occurred while applying object ";
    const APPLY: &str = ": Apply failed with ";
    let (_, rest) = log.rsplit_once(OBJECT)?;
    let (object, rest) = rest.split_once(APPLY)?;
    let (place, kind) = object.split_once(", Kind=")?;
    let (place, _group_version) = place.split_once(' ')?;
    let (namespace, name) = place.split_once('/')?;
    // `1 conflict: …` or `2 conflicts: …`.
    let (_, rest) = rest.split_once(": ")?;
    let mut fields = Vec::new();
    let mut manager = None;
    for line in rest.lines() {
        if let Some(path) = line.strip_prefix("- ") {
            let manager: &str = manager?;
            fields.push(ConflictField {
                field: path.trim().to_owned(),
                manager: manager.to_owned(),
            });
        } else if let Some(after) = line
            .strip_prefix("conflict with \"")
            .or_else(|| line.strip_prefix("conflicts with \""))
        {
            let (name, after) = after.split_once('"')?;
            manager = Some(name);
            // One field: its path follows the manager on the same line.
            if let Some((_, path)) = after.split_once(": ")
                && !path.trim().is_empty()
            {
                fields.push(ConflictField {
                    field: path.trim().to_owned(),
                    manager: name.to_owned(),
                });
            }
        } else {
            break;
        }
    }
    (!fields.is_empty() && !name.is_empty()).then(|| Conflict {
        kind: kind.trim().to_owned(),
        namespace: Some(namespace.to_owned()).filter(|n| !n.is_empty()),
        name: name.to_owned(),
        fields,
    })
}

/// The place to take over for a conflict of the step's Helm Job: the step's `HelmChart`.
///
/// A request whose `take_over` names it writes `spec.forceConflicts: true` on it, and
/// helm-controller then runs Helm with `--force-conflicts`. `None` for a step without its own
/// `HelmChart`, such as one that only adds values to another release.
#[must_use]
pub fn chart(step: &StepPlan) -> Option<&Place> {
    step.writes
        .iter()
        .filter_map(|w| w.place.as_ref())
        .find(|p| p.resource.kind == HelmChart::KIND)
}

/// Whether a container of the Pod waits on its image.
#[must_use]
pub fn image_pull_failed(pod: &Pod) -> bool {
    pod.status
        .iter()
        .flat_map(|s| s.container_statuses.iter().flatten())
        .filter_map(|c| c.state.as_ref()?.waiting.as_ref()?.reason.as_deref())
        .any(|reason| matches!(reason, "ErrImagePull" | "ImagePullBackOff"))
}

/// The newest failed Pod, or else the newest Pod.
#[must_use]
pub fn newest(pods: &[Pod]) -> Option<&Pod> {
    let failed =
        |pod: &&Pod| pod.status.as_ref().and_then(|s| s.phase.as_deref()) == Some("Failed");
    let created = |pod: &&Pod| pod.metadata.creation_timestamp.as_ref().map(|t| t.0);
    pods.iter()
        .filter(failed)
        .max_by_key(created)
        .or_else(|| pods.iter().max_by_key(created))
}

/// The cause from the newest Pod, if any, and the tail of its log, if it could be read. A Pod
/// whose log cannot be read is unreadable, not gone.
#[must_use]
pub fn decide(pod: Option<&Pod>, log: Option<&str>) -> Cause {
    match (pod, log) {
        (None, _) => Cause::Gone,
        (Some(pod), _) if image_pull_failed(pod) => Cause::ImagePull,
        (Some(_), log) => log.map_or(Cause::Unreadable, classify),
    }
}

/// What the Job's `Failed` condition says: its reason and when it turned `True`.
#[must_use]
pub fn condition(job: &Job) -> (Option<&str>, Option<Timestamp>) {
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
#[must_use]
pub fn describe(job: &str, reason: Option<&str>, at: Option<Timestamp>, cause: Cause) -> String {
    let reason = reason.map_or_else(String::new, |r| format!(" ({r})"));
    let at = at.map_or_else(String::new, |t| format!(" at {t}"));
    format!("Helm Job {job} failed{reason}{at}: {}", cause.text())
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

    /// Helm's CRD install over a CRD whose `.spec.versions` the Velero CLI owns: `installCRDs`
    /// (`pkg/action/install.go`) and `patchResourceServerSide` (`pkg/kube/client.go`) around
    /// kube-apiserver's conflict text (apimachinery `managedfields/internal/conflict.go`).
    const CRD_CONFLICT: &str = "Error: INSTALLATION FAILED: failed to install CRD crds/backuprepositories.yaml: conflict occurred while applying object /backuprepositories.velero.io apiextensions.k8s.io/v1, Kind=CustomResourceDefinition: Apply failed with 1 conflict: conflict with \"velero-cli\": .spec.versions";
    /// The text for conflicts with several managers.
    const CONFLICTS: &str = "Error: UPGRADE FAILED: conflict occurred while applying object velero/velero apps/v1, Kind=Deployment: Apply failed with 3 conflicts: conflicts with \"kubectl\" using apps/v1:\n- .spec.replicas\n- .spec.template.spec.containers[name=\"velero\"].image\nconflicts with \"kubectl-edit\" using apps/v1 at 2026-01-02T03:04:05Z:\n- .metadata.labels.tier\nhelm.go:92: [debug] the rest";

    #[test]
    fn reads_the_object_manager_and_fields_of_a_conflict() {
        let crd = conflict(CRD_CONFLICT).unwrap();
        assert_eq!(
            crd,
            Conflict {
                kind: "CustomResourceDefinition".to_owned(),
                namespace: None,
                name: "backuprepositories.velero.io".to_owned(),
                fields: vec![ConflictField {
                    field: ".spec.versions".to_owned(),
                    manager: "velero-cli".to_owned(),
                }],
            }
        );
        assert_eq!(
            crd.to_string(),
            "CustomResourceDefinition backuprepositories.velero.io: .spec.versions (velero-cli)"
        );
        let field = |field: &str, manager: &str| ConflictField {
            field: field.to_owned(),
            manager: manager.to_owned(),
        };
        let deployment = conflict(CONFLICTS).unwrap();
        assert_eq!(
            (deployment.namespace.as_deref(), deployment.name.as_str()),
            (Some("velero"), "velero")
        );
        assert_eq!(
            deployment.fields,
            [
                field(".spec.replicas", "kubectl"),
                field(
                    ".spec.template.spec.containers[name=\"velero\"].image",
                    "kubectl"
                ),
                field(".metadata.labels.tier", "kubectl-edit"),
            ]
        );
        assert_eq!(classify(CONFLICTS), Cause::FieldConflict);
        assert_eq!(conflict(CONFLICT), None);
        assert_eq!(conflict(TIMEOUT), None);
    }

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
