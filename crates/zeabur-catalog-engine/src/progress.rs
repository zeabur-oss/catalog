//! How far a step of an install, or a health check, has come.
//!
//! Readiness follows kstatus [kstatus] through [`crate::readiness`]. A `HelmChart` has no
//! `observedGeneration`, and helm-controller replaces its Job whenever the chart changes, so a
//! chart is ready when the Job its status names was created at or after the engine's last write
//! of the chart and has completed [helm-controller].
//!
//! [kstatus]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/README.md
//! [helm-controller]: https://github.com/k3s-io/helm-controller/blob/v0.16.27/pkg/controllers/chart/chart.go

use std::fmt;

use k8s_openapi::Resource as _;
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use kube_core::DynamicObject;
use serde::Deserialize;
use zeabur_catalog_format::component::{Health, HealthResource};

use crate::objects::{FIELD_MANAGER, HelmChart, SETTINGS_FIELD_MANAGER, ServedResource};
use crate::readiness::{self, Explained, GenericStatus, Reason, Status};

/// How far one step, or one check, has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Not written yet.
    Pending,
    /// Written; the controller works on it.
    Waiting(Awaited),
    /// Done.
    Ready,
    /// It will not get ready without a change: why.
    Failed(String),
}

/// The object that a waiting step or check waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Awaited {
    /// Its kind.
    pub kind: String,
    /// Its namespace; `None` for a cluster-scoped object, or one that does not exist yet.
    pub namespace: Option<String>,
    /// Its name; `None` when a check selects its objects by label and finds none.
    pub name: Option<String>,
    /// What kstatus says about it; `None` when there is nothing to judge yet, such as a
    /// `HelmChart` whose Job helm-controller has not created.
    pub reason: Option<Reason>,
}

impl fmt::Display for Awaited {
    /// `<kind> <namespace>/<name>: <reason>`, without the parts it does not have.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.kind)?;
        if let Some(name) = &self.name {
            let namespace = self.namespace.as_deref().map(|n| format!("{n}/"));
            write!(f, " {}{name}", namespace.unwrap_or_default())?;
        }
        match self.reason {
            Some(reason) => write!(f, ": {reason}"),
            None => Ok(()),
        }
    }
}

impl Awaited {
    pub(crate) fn of(kind: &str, metadata: &ObjectMeta, reason: Option<Reason>) -> Self {
        Self {
            kind: kind.to_owned(),
            namespace: metadata.namespace.clone(),
            name: metadata.name.clone(),
            reason,
        }
    }

    /// The object of a health check that does not exist yet.
    pub(crate) fn absent(resource: &HealthResource) -> Self {
        Self {
            kind: resource.kind.clone(),
            namespace: resource.namespace.clone(),
            name: resource.name.clone(),
            reason: None,
        }
    }
}

/// When the engine last wrote the object, as either of its field managers: a person's layer
/// changes the release as much as the chart does.
fn written_at(metadata: &ObjectMeta) -> Option<Timestamp> {
    metadata
        .managed_fields
        .iter()
        .flatten()
        .filter(|m| {
            matches!(
                m.manager.as_deref(),
                Some(FIELD_MANAGER | SETTINGS_FIELD_MANAGER)
            )
        })
        .filter_map(|m| m.time.as_ref().map(|t| t.0))
        .max()
}

/// Whether a `HelmChart` is installed as last written.
///
/// `job`, the Job its status names, must be created at or after the engine's last write and
/// complete, and the `Failed` condition must not be `True`. The condition has no time, so a failure
/// counts only while its Job is not older than the write.
#[must_use]
pub fn chart_progress(chart: &HelmChart, job: Option<&Job>) -> Progress {
    progress_since(written_at(&chart.metadata), chart, job)
}

/// Whether the `HelmChart` a `HelmChartConfig` changes is installed with it: as
/// [`chart_progress`], with the Job created at or after the engine's last write of the config.
#[must_use]
pub fn config_progress(config: &ObjectMeta, chart: &HelmChart, job: Option<&Job>) -> Progress {
    progress_since(written_at(config), chart, job)
}

fn progress_since(written: Option<Timestamp>, chart: &HelmChart, job: Option<&Job>) -> Progress {
    let conditions = chart
        .status
        .as_ref()
        .map_or(&[][..], |s| s.conditions.as_slice());
    let current = job.map(|job| {
        let created = job.metadata.creation_timestamp.as_ref().map(|t| t.0);
        match (written, created) {
            (Some(written), Some(created)) => created >= truncate(written),
            (None, Some(_)) => true,
            (_, None) => false,
        }
    });
    if current != Some(false)
        && let Some(failed) = conditions
            .iter()
            .find(|c| c.kind == "Failed" && c.status == "True")
    {
        return Progress::Failed(failed.message.clone().unwrap_or_default());
    }
    let Some(job) = job.filter(|_| current == Some(true)) else {
        return Progress::Waiting(Awaited::of(HelmChart::KIND, &chart.metadata, None));
    };
    let state = readiness::job(job);
    match (state.status, state.reason) {
        (Status::Current, Reason::JobComplete) => Progress::Ready,
        (Status::Failed, _) => Progress::Failed(format!(
            "the Helm Job {} failed",
            job.metadata.name.as_deref().unwrap_or_default()
        )),
        _ => Progress::Waiting(Awaited::of(Job::KIND, &job.metadata, Some(state.reason))),
    }
}

/// Kubernetes keeps timestamps to the second, so a Job created in the second of the write
/// counts as after it.
fn truncate(t: Timestamp) -> Timestamp {
    Timestamp::from_second(t.as_second()).unwrap_or(t)
}

/// Whether an inline object of `group` and `kind` is ready, by kstatus.
///
/// The built-in kinds that [`crate::readiness`] knows follow the rule of their kind, a CRD
/// follows `Established`, and the rest follow the generic rule. A failure names the object and
/// its reason or condition.
#[must_use]
pub fn object_progress(
    group: &str,
    kind: &str,
    object: Option<&DynamicObject>,
    now: Timestamp,
) -> Progress {
    let Some(object) = object else {
        return Progress::Pending;
    };
    kstatus(group, kind, object, now)
        .unwrap_or_else(|| Progress::Waiting(Awaited::of(kind, &object.metadata, None)))
}

/// Progress of a component's applied object. An ACME issuer is ready when its `Ready` condition is
/// `True`, after its account registers. Without `acme_registration` it is ready at once: for a
/// cluster that cannot reach the ACME server.
pub(crate) fn component_object_progress(
    group: &str,
    kind: &str,
    object: &DynamicObject,
    now: Timestamp,
    acme_registration: bool,
) -> Progress {
    if group == "cert-manager.io"
        && matches!(kind, "ClusterIssuer" | "Issuer")
        && object.metadata.deletion_timestamp.is_none()
        && parsed::<Issuer>(object).is_some_and(|issuer| issuer.spec.acme.is_some())
    {
        return if acme_registration {
            condition_progress(kind, object, "Ready")
        } else {
            Progress::Ready
        };
    }
    object_progress(group, kind, Some(object), now)
}

/// The spec of a cert-manager issuer.
#[derive(Deserialize)]
struct Issuer {
    /// The configuration that selects the issuer implementation.
    spec: IssuerSpec,
}

/// The issuer configuration fields used by the component install.
#[derive(Deserialize)]
struct IssuerSpec {
    /// Present when registration depends on an external ACME server.
    acme: Option<serde::de::IgnoredAny>,
}

/// The kstatus answer for `object`; `None` when it does not parse as its kind.
fn kstatus(group: &str, kind: &str, object: &DynamicObject, now: Timestamp) -> Option<Progress> {
    let answer = |explained: Explained<'_>| progress(kind, &object.metadata, explained);
    Some(match (group, kind) {
        ("apps", "Deployment") => answer(readiness::deployment(&parsed(object)?).into()),
        ("apps", "StatefulSet") => answer(readiness::stateful_set(&parsed(object)?).into()),
        ("apps", "DaemonSet") => answer(readiness::daemon_set(&parsed(object)?).into()),
        ("", "Pod") => answer(readiness::pod(&parsed(object)?, now).into()),
        ("batch", "Job") => answer(readiness::job(&parsed(object)?).into()),
        ("apiextensions.k8s.io", "CustomResourceDefinition") => {
            answer(readiness::custom_resource_definition(&parsed(object)?))
        }
        _ => answer(readiness::generic(&object.metadata, &status_of(object)?)),
    })
}

fn progress(kind: &str, metadata: &ObjectMeta, explained: Explained<'_>) -> Progress {
    let name = metadata.name.as_deref().unwrap_or_default();
    let reason = explained.readiness.reason;
    match explained.readiness.status {
        Status::Current => Progress::Ready,
        Status::InProgress => Progress::Waiting(Awaited::of(kind, metadata, Some(reason))),
        Status::Failed => Progress::Failed(explained.cause.map_or_else(
            || format!("{kind} {name}: {reason}"),
            |cause| format!("{kind} {name}: {cause}"),
        )),
    }
}

fn parsed<K: serde::de::DeserializeOwned>(object: &DynamicObject) -> Option<K> {
    serde_json::to_value(object)
        .and_then(serde_json::from_value)
        .ok()
}

/// The `status` fields the generic rule reads.
fn status_of(object: &DynamicObject) -> Option<GenericStatus> {
    #[derive(Deserialize)]
    struct Body {
        #[serde(default)]
        status: GenericStatus,
    }
    serde_json::from_value::<Body>(object.data.clone())
        .ok()
        .map(|body| body.status)
}

/// The served resource of a health check's objects: the one of their `apiVersion` and `kind`.
#[must_use]
pub fn health_resource<'a>(
    resource: &HealthResource,
    served: &'a [ServedResource],
) -> Option<&'a ServedResource> {
    served.iter().find(|r| {
        r.group == resource.group() && r.version == resource.version() && r.kind == resource.kind
    })
}

/// Whether a health check passes on `objects` of `resource`, the objects it names.
///
/// Without a `condition`, each object is Current by kstatus: the rule of its kind in
/// [`crate::readiness`], or the generic rule. With one, each object passes the generic rule's
/// checks of deletion, generation, `Reconciling` and `Stalled`, and has the condition `True`:
/// kstatus counts an object with none of the conditions it knows as Current, so a check of a kind
/// such as `APIService` names its condition. No object yet is waiting. A failure names the
/// object and its reason or condition.
#[must_use]
pub fn check_progress(
    check: &Health,
    resource: &ServedResource,
    objects: &[DynamicObject],
    now: Timestamp,
) -> Progress {
    if objects.is_empty() {
        return Progress::Waiting(Awaited::absent(&check.resource));
    }
    let (group, kind) = (resource.group.as_str(), resource.kind.as_str());
    let mut waiting = None;
    for object in objects {
        let progress = check.condition.as_deref().map_or_else(
            || object_progress(group, kind, Some(object), now),
            |condition| condition_progress(kind, object, condition),
        );
        match progress {
            Progress::Ready => {}
            Progress::Failed(why) => return Progress::Failed(why),
            Progress::Pending => {}
            Progress::Waiting(on) => {
                waiting.get_or_insert(on);
            }
        }
    }
    waiting.map_or(Progress::Ready, Progress::Waiting)
}

/// `condition` of `object` is `True`, once the generic rule finds the object observed, not
/// reconciling and not stalled.
fn condition_progress(kind: &str, object: &DynamicObject, condition: &str) -> Progress {
    let metadata = &object.metadata;
    let Some(status) = status_of(object) else {
        return Progress::Waiting(Awaited::of(kind, metadata, None));
    };
    let explained = readiness::generic(metadata, &status);
    let reason = explained.readiness.reason;
    if explained.readiness.status == Status::Failed {
        return progress(kind, metadata, explained);
    }
    let unsettled = [
        Reason::Terminating,
        Reason::LatestGenerationNotObserved,
        Reason::Reconciling,
    ];
    let holds = status
        .conditions
        .iter()
        .any(|c| c.type_ == condition && c.status == "True");
    if holds && !unsettled.contains(&reason) {
        Progress::Ready
    } else {
        // An object that is current by the generic rule still lacks the condition.
        let reason = Some(reason).filter(|_| !explained.readiness.is_current());
        Progress::Waiting(Awaited::of(kind, metadata, reason))
    }
}

/// A check's `timeout`, such as `60s` or `5m`, in seconds; 300 when it does not read.
#[must_use]
pub fn timeout_seconds(text: &str) -> i64 {
    let (number, unit) = text.split_at(
        text.find(|c: char| !c.is_ascii_digit())
            .unwrap_or(text.len()),
    );
    let n: i64 = number.parse().unwrap_or(0);
    match unit {
        "s" | "" if n > 0 => n,
        "m" if n > 0 => n * 60,
        "h" if n > 0 => n * 3600,
        _ => 300,
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_types,
        reason = "the cases are objects as JSON, the shape the API server gives"
    )]

    use std::collections::BTreeMap;

    use serde_json::{Value, json};
    use zeabur_catalog_format::component::LabelSelector;

    use super::*;

    /// A health check of the objects of `api_version` and `kind` that `selector` selects, or of
    /// the one named `name`.
    fn health(
        api_version: &str,
        kind: &str,
        name: Option<&str>,
        selector: Option<LabelSelector>,
        condition: Option<&str>,
    ) -> Health {
        Health {
            name: "check".to_owned(),
            resource: HealthResource {
                api_version: api_version.to_owned(),
                kind: kind.to_owned(),
                namespace: None,
                name: name.map(str::to_owned),
                selector,
            },
            condition: condition.map(str::to_owned),
            timeout: "60s".to_owned(),
            advice: String::new(),
        }
    }

    /// The health check `controller` of cert-manager.
    fn controller() -> Health {
        health("apps/v1", "Deployment", Some("cert-manager"), None, None)
    }

    fn waiting(kind: &str, name: &str, reason: Option<Reason>) -> Progress {
        Progress::Waiting(Awaited {
            kind: kind.to_owned(),
            namespace: None,
            name: Some(name.to_owned()),
            reason,
        })
    }

    fn chart(written: &str, conditions: &Value) -> HelmChart {
        serde_json::from_value(json!({
            "metadata": {
                "name": "cert-manager",
                "managedFields": [
                    {"manager": "zeabur", "operation": "Apply", "time": written},
                    {"manager": "helm-controller", "operation": "Update", "time": "2030-01-01T00:00:00Z"},
                ],
            },
            "status": {"jobName": "helm-install-cert-manager", "conditions": conditions},
        }))
        .unwrap()
    }

    fn job(created: &str, conditions: &Value) -> Job {
        serde_json::from_value(json!({
            "metadata": {"name": "helm-install-cert-manager", "creationTimestamp": created},
            "status": {"conditions": conditions},
        }))
        .unwrap()
    }

    fn complete() -> Value {
        json!([
            {"type": "SuccessCriteriaMet", "status": "True"},
            {"type": "Complete", "status": "True"},
        ])
    }

    #[test]
    fn an_acme_issuer_waits_for_its_account_to_register() {
        let issuer = |status: &str| {
            serde_json::from_value(json!({
                "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
                "metadata": {"name": "letsencrypt"},
                "spec": {"acme": {"server": "https://acme.example.test"}},
                "status": {"conditions": [{"type": "Ready", "status": status}]}
            }))
            .unwrap()
        };
        let progress = |issuer: &DynamicObject, acme_registration| {
            component_object_progress(
                "cert-manager.io",
                "ClusterIssuer",
                issuer,
                Timestamp::now(),
                acme_registration,
            )
        };
        let unreported = serde_json::from_value(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "letsencrypt"},
            "spec": {"acme": {"server": "https://acme.example.test"}}
        }))
        .unwrap();
        assert_eq!(
            progress(&unreported, true),
            waiting("ClusterIssuer", "letsencrypt", None)
        );
        assert_eq!(
            progress(&issuer("False"), true),
            waiting("ClusterIssuer", "letsencrypt", Some(Reason::NotReady))
        );
        assert_eq!(progress(&issuer("True"), true), Progress::Ready);
        // A cluster that cannot reach the ACME server.
        assert_eq!(progress(&issuer("False"), false), Progress::Ready);
    }

    #[test]
    fn a_chart_is_ready_when_the_job_after_the_last_write_completed() {
        let written = "2026-11-19T10:00:00.400Z";
        let c = chart(written, &json!([]));
        assert_eq!(
            chart_progress(&c, None),
            waiting("HelmChart", "cert-manager", None)
        );
        // The Job of the write before.
        let old = job("2026-11-19T09:00:00Z", &complete());
        assert_eq!(
            chart_progress(&c, Some(&old)),
            waiting("HelmChart", "cert-manager", None)
        );
        // Created in the same second as the write.
        let now = job("2026-11-19T10:00:00Z", &complete());
        assert_eq!(chart_progress(&c, Some(&now)), Progress::Ready);
        let running = job("2026-11-19T10:00:01Z", &json!([]));
        assert_eq!(
            chart_progress(&c, Some(&running)),
            waiting(
                "Job",
                "helm-install-cert-manager",
                Some(Reason::JobNotStarted)
            )
        );
    }

    /// Given a layer applied as the settings field manager after the chart's Job completed, when
    /// the config's progress is read, then it waits for the Job after that write.
    #[test]
    fn a_config_waits_for_the_job_after_the_last_write_of_the_layer() {
        let c = chart("2026-11-19T09:00:00Z", &json!([]));
        let config: ObjectMeta = serde_json::from_value(json!({
            "name": "cert-manager",
            "managedFields": [
                {"manager": "zeabur", "operation": "Apply", "time": "2026-11-19T09:00:00Z"},
                {"manager": "zeabur-settings", "operation": "Apply", "time": "2026-11-19T10:00:00Z"},
            ],
        }))
        .unwrap();
        let before = job("2026-11-19T09:30:00Z", &complete());
        assert_eq!(
            config_progress(&config, &c, Some(&before)),
            waiting("HelmChart", "cert-manager", None)
        );
        let after = job("2026-11-19T10:00:05Z", &complete());
        assert_eq!(config_progress(&config, &c, Some(&after)), Progress::Ready);
    }

    #[test]
    fn a_failed_chart_or_job_is_a_failure() {
        let failed = chart(
            "2026-11-19T10:00:00Z",
            &json!([{"type": "Failed", "status": "True", "message": "chart not found"}]),
        );
        assert_eq!(
            chart_progress(&failed, None),
            Progress::Failed("chart not found".to_owned())
        );

        let c = chart("2026-11-19T10:00:00Z", &json!([]));
        let j = job(
            "2026-11-19T10:00:02Z",
            &json!([{"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"}]),
        );
        assert!(matches!(chart_progress(&c, Some(&j)), Progress::Failed(_)));
    }

    #[test]
    fn a_failure_of_the_job_before_the_last_write_waits_for_the_next_job() {
        let failed = chart(
            "2026-11-19T10:00:00Z",
            &json!([{"type": "Failed", "status": "True", "message": "the old values"}]),
        );
        let before = job(
            "2026-11-19T09:59:00Z",
            &json!([{"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"}]),
        );
        assert_eq!(
            chart_progress(&failed, Some(&before)),
            waiting("HelmChart", "cert-manager", None)
        );
        let after = job(
            "2026-11-19T10:00:01Z",
            &json!([{"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"}]),
        );
        assert!(matches!(
            chart_progress(&failed, Some(&after)),
            Progress::Failed(_)
        ));
    }

    fn object(v: Value) -> DynamicObject {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn an_inline_object_is_ready_by_the_kstatus_rule_of_its_kind() {
        let now = Timestamp::from_second(2_000_000_000).unwrap();
        let progress = |group, kind, v: Value| object_progress(group, kind, Some(&object(v)), now);
        assert_eq!(
            object_progress("", "ConfigMap", None, now),
            Progress::Pending
        );
        let plain = json!({"kind": "ConfigMap", "apiVersion": "v1", "metadata": {}});
        let issuer = |status: &str| {
            json!({"metadata": {"name": "letsencrypt", "generation": 1},
                "status": {"conditions": [{"type": "Ready", "status": status}]}})
        };
        let unobserved = json!({"metadata": {"name": "letsencrypt", "generation": 2},
            "status": {"observedGeneration": 1,
                "conditions": [{"type": "Ready", "status": "True"}]}});
        let crd = |conditions: Value| {
            json!({"metadata": {"name": "issuers.cert-manager.io"},
                "spec": {"group": "cert-manager.io", "scope": "Namespaced",
                    "names": {"plural": "issuers", "kind": "Issuer"}, "versions": []},
                "status": {"conditions": conditions}})
        };
        let fresh_deployment = json!({"metadata": {"name": "webhook", "generation": 1},
            "spec": {"replicas": 1, "selector": {}, "template": {}}});
        let cases = [
            ("a ConfigMap", "", "ConfigMap", plain, Progress::Ready),
            (
                "not ready",
                "cert-manager.io",
                "Issuer",
                issuer("False"),
                waiting("Issuer", "letsencrypt", Some(Reason::NotReady)),
            ),
            (
                "ready",
                "cert-manager.io",
                "Issuer",
                issuer("True"),
                Progress::Ready,
            ),
            (
                "an older generation",
                "cert-manager.io",
                "Issuer",
                unobserved,
                waiting(
                    "Issuer",
                    "letsencrypt",
                    Some(Reason::LatestGenerationNotObserved),
                ),
            ),
            (
                "a CRD not established",
                "apiextensions.k8s.io",
                "CustomResourceDefinition",
                crd(json!([])),
                waiting(
                    "CustomResourceDefinition",
                    "issuers.cert-manager.io",
                    Some(Reason::Installing),
                ),
            ),
            (
                "an established CRD",
                "apiextensions.k8s.io",
                "CustomResourceDefinition",
                crd(json!([{"type": "Established", "status": "True"}])),
                Progress::Ready,
            ),
            (
                "a Deployment with no replica yet",
                "apps",
                "Deployment",
                fresh_deployment,
                waiting("Deployment", "webhook", Some(Reason::LessReplicas)),
            ),
        ];
        for (name, group, kind, v, expected) in cases {
            assert_eq!(progress(group, kind, v), expected, "{name}");
        }
    }

    #[test]
    fn a_failed_object_says_its_reason_and_condition() {
        let now = Timestamp::from_second(2_000_000_000).unwrap();
        let stalled = object(
            json!({"metadata": {"name": "pg"}, "status": {"conditions": [
            {"type": "Stalled", "status": "True", "reason": "BadSpec",
             "message": "no such storage class"}]}}),
        );
        assert_eq!(
            object_progress("postgresql.cnpg.io", "Cluster", Some(&stalled), now),
            Progress::Failed("Cluster pg: Stalled: BadSpec: no such storage class".to_owned())
        );
        let past_deadline = object(json!({"metadata": {"name": "webhook"},
            "spec": {"selector": {}, "template": {}, "progressDeadlineSeconds": 600},
            "status": {"conditions": [{"type": "Progressing", "status": "False",
                "reason": "ProgressDeadlineExceeded"}]}}));
        assert_eq!(
            object_progress("apps", "Deployment", Some(&past_deadline), now),
            Progress::Failed("Deployment webhook: ProgressDeadlineExceeded".to_owned())
        );
    }

    fn served(group: &str, kind: &str) -> ServedResource {
        let lower = kind.to_ascii_lowercase();
        ServedResource {
            group: group.to_owned(),
            version: "v1".to_owned(),
            resource: if lower.ends_with('s') {
                format!("{lower}es")
            } else {
                format!("{lower}s")
            },
            kind: kind.to_owned(),
            namespaced: true,
            verbs: Vec::new(),
        }
    }

    #[test]
    fn a_health_check_finds_its_resource_by_api_version_and_kind() {
        let all = [
            served("", "Node"),
            served("", "Pod"),
            served("apps", "Deployment"),
            served("longhorn.io", "Node"),
            served("gateway.networking.k8s.io", "GatewayClass"),
        ];
        let found = |api_version, kind| {
            let check = health(api_version, kind, Some("x"), None, None);
            health_resource(&check.resource, &all).map(|r| r.group.as_str())
        };
        assert_eq!(found("apps/v1", "Deployment"), Some("apps"));
        assert_eq!(found("v1", "Pod"), Some(""));
        assert_eq!(found("v1", "Node"), Some(""));
        assert_eq!(found("longhorn.io/v1", "Node"), Some("longhorn.io"));
        assert_eq!(
            found("gateway.networking.k8s.io/v1", "GatewayClass"),
            Some("gateway.networking.k8s.io")
        );
        assert_eq!(found("apps/v1beta2", "Deployment"), None);
        assert_eq!(found("apiregistration.k8s.io/v1", "APIService"), None);
    }

    #[test]
    fn a_health_check_reads_its_workloads_by_kstatus() {
        let check = &controller();
        let resource = served("apps", "Deployment");
        let now = Timestamp::from_second(2_000_000_000).unwrap();
        assert_eq!(
            check_progress(check, &resource, &[], now),
            waiting("Deployment", "cert-manager", None)
        );

        let deployment = |available: i32| {
            object(json!({
                "apiVersion": "apps/v1",
                "kind": "Deployment",
                "metadata": {"name": "cert-manager", "generation": 1},
                "spec": {"replicas": 1, "selector": {}, "template": {}},
                "status": {
                    "observedGeneration": 1,
                    "replicas": 1,
                    "updatedReplicas": 1,
                    "readyReplicas": available,
                    "availableReplicas": available,
                    "conditions": [{"type": "Available", "status": if available > 0 { "True" } else { "False" }}],
                },
            }))
        };
        assert_eq!(
            check_progress(check, &resource, &[deployment(0)], now),
            waiting("Deployment", "cert-manager", Some(Reason::LessAvailable))
        );
        assert_eq!(
            check_progress(check, &resource, &[deployment(1)], now),
            Progress::Ready
        );
    }

    #[test]
    fn a_health_check_condition_counts_once_the_generation_is_observed() {
        // Longhorn's `nodes-ready` check.
        let every = Some(LabelSelector::default());
        let check = health("longhorn.io/v1beta2", "Node", None, every, Some("Ready"));
        let resource = served("longhorn.io", "Node");
        let now = Timestamp::from_second(2_000_000_000).unwrap();
        let node = |observed: i64| {
            object(json!({"metadata": {"name": "n1", "generation": 2},
                "status": {"observedGeneration": observed,
                    "conditions": [{"type": "Ready", "status": "True"}]}}))
        };
        assert_eq!(
            check_progress(&check, &resource, &[node(1)], now),
            waiting("Node", "n1", Some(Reason::LatestGenerationNotObserved))
        );
        assert_eq!(
            check_progress(&check, &resource, &[node(2)], now),
            Progress::Ready
        );
    }

    #[test]
    fn a_condition_overrides_kstatus_for_a_kind_it_cannot_judge() {
        // kstatus finds an APIService with no condition it knows Current.
        let check = health(
            "apiregistration.k8s.io/v1",
            "APIService",
            Some("v1beta1.metrics.k8s.io"),
            None,
            Some("Available"),
        );
        let resource = served("apiregistration.k8s.io", "APIService");
        let now = Timestamp::from_second(2_000_000_000).unwrap();
        let service = |available: &str| {
            object(json!({"metadata": {"name": "v1beta1.metrics.k8s.io"},
                "status": {"conditions": [{"type": "Available", "status": available}]}}))
        };
        assert_eq!(
            check_progress(&check, &resource, &[service("False")], now),
            waiting("APIService", "v1beta1.metrics.k8s.io", None)
        );
        assert_eq!(
            check_progress(&check, &resource, &[service("True")], now),
            Progress::Ready
        );
        let without = health(
            "apiregistration.k8s.io/v1",
            "APIService",
            Some("v1beta1.metrics.k8s.io"),
            None,
            None,
        );
        assert_eq!(
            check_progress(&without, &resource, &[service("False")], now),
            Progress::Ready
        );
    }

    #[test]
    fn a_pod_check_reads_its_pods_by_kstatus() {
        // Traefik's `controller` check.
        let selector = LabelSelector {
            match_labels: BTreeMap::from([(
                "app.kubernetes.io/name".to_owned(),
                "traefik".to_owned(),
            )]),
            match_expressions: Vec::new(),
        };
        let check = health("v1", "Pod", None, Some(selector), None);
        let resource = served("", "Pod");
        let now = Timestamp::from_second(2_000_000_000).unwrap();
        let pod = |phase: &str, ready: &str| {
            object(json!({"metadata": {"name": "traefik-1"},
                "status": {"phase": phase,
                    "conditions": [{"type": "Ready", "status": ready}]}}))
        };
        let progress = |phase, ready| check_progress(&check, &resource, &[pod(phase, ready)], now);
        assert_eq!(
            progress("Running", "False"),
            waiting("Pod", "traefik-1", Some(Reason::PodRunningNotReady))
        );
        assert_eq!(progress("Running", "True"), Progress::Ready);

        let crashing = object(json!({"metadata": {"name": "traefik-1"},
            "status": {"phase": "Running",
                "conditions": [{"type": "Ready", "status": "False"}],
                "containerStatuses": [{"name": "traefik", "image": "traefik", "imageID": "",
                    "ready": false, "restartCount": 5,
                    "state": {"waiting": {"reason": "CrashLoopBackOff"}}}]}}));
        assert!(matches!(
            check_progress(&check, &resource, &[crashing], now),
            Progress::Failed(_)
        ));
    }

    #[test]
    fn a_check_timeout_reads_seconds_and_minutes() {
        assert_eq!(timeout_seconds("60s"), 60);
        assert_eq!(timeout_seconds("5m"), 300);
        assert_eq!(timeout_seconds("soon"), 300);
    }
}
