//! The wait until every object of a release is Current by kstatus.

use std::collections::BTreeMap;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::jiff::Timestamp;
use kube_core::DynamicObject;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use zeabur_catalog_engine::job::ObjectRef;
use zeabur_catalog_engine::objects::{CHART_NAMESPACE, HelmChart, HelmChartConfig};
use zeabur_catalog_engine::progress::{
    Progress, acme_issuer, component_object_progress, config_progress, explain,
};
use zeabur_catalog_engine::readiness::Status;

use crate::tool::capture;

/// How often the objects are read again.
const INTERVAL: Duration = Duration::from_secs(2);

/// What one read of the objects says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Read {
    /// Every object is Current.
    Current,
    /// Objects that are not Current yet, and why.
    Waiting(Vec<(ObjectRef, String)>),
    /// An object that will not become Current without a change, and why.
    Failed(String),
}

/// Reads `expected` until each is Current, calling `waiting` whenever
/// the reason an object waits changes.
///
/// # Errors
///
/// An object fails, a read fails, or `deadline` passes first.
pub(crate) fn until_current(
    expected: &[ObjectRef],
    namespace: &str,
    acme_registration: bool,
    deadline: Instant,
    mut waiting: impl FnMut(&ObjectRef, &str),
) -> Result<(), String> {
    let mut told: BTreeMap<ObjectRef, String> = BTreeMap::new();
    loop {
        let mut objects = Vec::new();
        for (resource, object_namespace, names) in queries(expected, namespace) {
            let listed = capture(
                Command::new("kubectl")
                    .args(["get", "--ignore-not-found", "--output=json", "--namespace"])
                    .arg(object_namespace)
                    .arg(resource)
                    .args(names),
            )?;
            objects.extend(found(&listed)?);
        }
        let pending = match read(
            expected,
            namespace,
            &objects,
            acme_registration,
            Timestamp::now(),
        ) {
            Read::Current => return Ok(()),
            Read::Failed(why) => return Err(why),
            Read::Waiting(pending) => pending,
        };
        for (object, why) in &pending {
            if told.get(object) != Some(why) {
                waiting(object, why);
                told.insert(object.clone(), why.clone());
            }
        }
        if Instant::now() >= deadline {
            let names: Vec<String> = pending
                .iter()
                .map(|(o, why)| format!("{o}: {why}"))
                .collect();
            return Err(format!("not Current in time: {}", names.join("; ")));
        }
        sleep(INTERVAL);
    }
}

/// Reads the Job `name` in the Job's own namespace until it is Complete, calling `blocked`
/// whenever the reason it is not changes.
///
/// # Errors
///
/// The Job failed or is gone, a read fails, or `deadline` passes first.
pub(crate) fn until_complete(
    name: &str,
    deadline: Instant,
    mut blocked: impl FnMut(&str),
) -> Result<(), String> {
    let mut told = String::new();
    loop {
        let listed = capture(Command::new("kubectl").args([
            "get",
            "job",
            name,
            "--ignore-not-found",
            "--output=json",
        ]))?;
        let job = if listed.iter().all(u8::is_ascii_whitespace) {
            None
        } else {
            Some(serde_json::from_slice::<Job>(&listed).map_err(|e| e.to_string())?)
        };
        let why = match job_state(job.as_ref()) {
            JobState::Complete => return Ok(()),
            JobState::Failed(why) => return Err(why),
            JobState::Running(why) => why,
        };
        if why != told {
            blocked(&why);
            told = why;
        }
        if Instant::now() >= deadline {
            return Err(format!("Job {name} is not Complete in time: {told}"));
        }
        sleep(INTERVAL);
    }
}

/// Reads the packaged `HelmChart` `name` and its `HelmChartConfig` in `kube-system` until
/// helm-controller has installed the chart with the config.
///
/// # Errors
///
/// The install failed, a read fails, or `deadline` passes first.
pub(crate) fn until_settled(name: &str, deadline: Instant) -> Result<(), String> {
    loop {
        let config: HelmChartConfig = get("helmchartconfigs.helm.cattle.io", name)?
            .ok_or_else(|| format!("HelmChartConfig {name} is gone"))?;
        let chart: HelmChart = get("helmcharts.helm.cattle.io", name)?
            .ok_or_else(|| format!("HelmChart {name} is gone"))?;
        let job = match chart.status.as_ref().and_then(|s| s.job_name.as_deref()) {
            Some(job) => get::<Job>("jobs.batch", job)?,
            None => None,
        };
        match config_progress(&config.metadata, &chart, job.as_ref()) {
            Progress::Ready => return Ok(()),
            Progress::Failed(why) => return Err(why),
            Progress::Pending | Progress::Waiting => {}
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "HelmChart {name} is not installed with its config in time"
            ));
        }
        sleep(INTERVAL);
    }
}

/// The object `name` of `resource` in `kube-system`, `None` when it does not exist.
fn get<T: DeserializeOwned>(resource: &str, name: &str) -> Result<Option<T>, String> {
    let listed = capture(Command::new("kubectl").args(get_args(resource, name)))?;
    if listed.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(&listed)
        .map(Some)
        .map_err(|e| e.to_string())
}

/// The arguments of [`get`]. The `managedFields` stay: they tell when a config was written.
const fn get_args<'a>(resource: &'a str, name: &'a str) -> [&'a str; 8] {
    [
        "get",
        "--ignore-not-found",
        "--output=json",
        "--show-managed-fields=true",
        "--namespace",
        CHART_NAMESPACE,
        resource,
        name,
    ]
}

/// Where a Job of [`zeabur_catalog_engine::job::Spec::after`] is.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum JobState {
    Complete,
    Running(String),
    Failed(String),
}

/// The state of `job` by its `Complete` and `Failed` conditions; a Job that is gone has failed,
/// since it will never complete.
pub(crate) fn job_state(job: Option<&Job>) -> JobState {
    let Some(job) = job else {
        return JobState::Failed("the Job is gone".to_owned());
    };
    let conditions = job
        .status
        .as_ref()
        .and_then(|s| s.conditions.as_deref())
        .unwrap_or_default();
    let holds = |kind: &str| {
        conditions
            .iter()
            .find(|c| c.type_ == kind && c.status == "True")
    };
    if holds("Complete").is_some() {
        return JobState::Complete;
    }
    if let Some(failed) = holds("Failed") {
        return JobState::Failed(
            failed
                .message
                .clone()
                .unwrap_or_else(|| "the Job failed".to_owned()),
        );
    }
    JobState::Running("the Job runs".to_owned())
}

/// One `kubectl get` per resource and namespace: the resource as `Kind.version.group`, the
/// namespace (the release's for an object that names none; kubectl ignores it for a
/// cluster-scoped kind), and the names.
fn queries<'a>(
    expected: &'a [ObjectRef],
    namespace: &'a str,
) -> Vec<(String, &'a str, Vec<&'a str>)> {
    let mut queries: BTreeMap<(String, &str), Vec<&str>> = BTreeMap::new();
    for object in expected {
        let resource = match object.api_version.split_once('/') {
            Some((group, version)) => format!("{}.{version}.{group}", object.kind),
            None => object.kind.clone(),
        };
        let at = object.namespace.as_deref().unwrap_or(namespace);
        queries
            .entry((resource, at))
            .or_default()
            .push(&object.name);
    }
    queries
        .into_iter()
        .map(|((resource, at), names)| (resource, at, names))
        .collect()
}

/// The objects of `kubectl get --output=json`: one object, a `List`, or nothing.
pub(crate) fn found(listed: &[u8]) -> Result<Vec<DynamicObject>, String> {
    #[derive(Deserialize)]
    struct List {
        #[serde(default)]
        items: Vec<DynamicObject>,
    }
    if listed.iter().all(u8::is_ascii_whitespace) {
        return Ok(Vec::new());
    }
    let object: DynamicObject = serde_json::from_slice(listed).map_err(|e| e.to_string())?;
    if object.types.as_ref().is_some_and(|t| t.kind == "List") {
        let list: List = serde_json::from_slice(listed).map_err(|e| e.to_string())?;
        return Ok(list.items);
    }
    Ok(vec![object])
}

/// Whether each of `expected` is Current among `found`: an object without a namespace is in
/// `namespace` when its kind is namespaced. An ACME issuer follows the engine's rule: with
/// `acme_registration` it waits for its `Ready` condition, else it is Current at once.
pub(crate) fn read(
    expected: &[ObjectRef],
    namespace: &str,
    found: &[DynamicObject],
    acme_registration: bool,
    now: Timestamp,
) -> Read {
    let mut pending = Vec::new();
    for object in expected {
        let group = object.api_version.rsplit_once('/').map_or("", |(g, _)| g);
        let matching = found.iter().find(|o| {
            o.types.as_ref().is_some_and(|t| t.kind == object.kind)
                && o.metadata.name.as_deref() == Some(&object.name)
                && match (&object.namespace, &o.metadata.namespace) {
                    (Some(want), Some(got)) => want == got,
                    (None, Some(got)) => got == namespace,
                    (_, None) => true,
                }
        });
        let Some(matching) = matching else {
            pending.push((object.clone(), "not found".to_owned()));
            continue;
        };
        if acme_issuer(group, &object.kind, matching) {
            match component_object_progress(group, &object.kind, matching, now, acme_registration) {
                Progress::Ready => {}
                Progress::Failed(why) => return Read::Failed(format!("{object}: {why}")),
                Progress::Pending | Progress::Waiting => {
                    pending.push((
                        object.clone(),
                        "its ACME account is not registered".to_owned(),
                    ));
                }
            }
            continue;
        }
        match explain(group, &object.kind, matching, now) {
            Some((Status::Current, _)) => {}
            Some((Status::InProgress, why)) => pending.push((object.clone(), why)),
            Some((Status::Failed, why)) => return Read::Failed(format!("{object}: {why}")),
            None => pending.push((object.clone(), "its status does not read".to_owned())),
        }
    }
    if pending.is_empty() {
        Read::Current
    } else {
        Read::Waiting(pending)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_types,
        reason = "objects as JSON, as kubectl writes them"
    )]

    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn a_settling_read_keeps_the_managed_fields_that_date_the_config() {
        assert!(
            get_args("helmchartconfigs.helm.cattle.io", "traefik")
                .contains(&"--show-managed-fields=true")
        );
    }

    fn deployment(ready: i32) -> Value {
        json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "web", "namespace": "app", "generation": 1},
            "spec": {"replicas": 1},
            "status": {"observedGeneration": 1, "replicas": 1, "updatedReplicas": 1,
                       "readyReplicas": ready, "availableReplicas": ready,
                       "conditions": [{"type": "Available",
                                       "status": if ready == 1 { "True" } else { "False" }}]}
        })
    }

    fn web() -> ObjectRef {
        ObjectRef {
            api_version: "apps/v1".to_owned(),
            kind: "Deployment".to_owned(),
            namespace: None,
            name: "web".to_owned(),
        }
    }

    fn objects(value: &Value) -> Vec<DynamicObject> {
        found(value.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn a_job_before_this_one_blocks_until_it_is_complete_and_fails_it_when_it_failed() {
        let job = |kind: &str| -> Job {
            serde_json::from_value(json!({
                "metadata": {"name": "component-cert-manager"},
                "status": {"conditions": [{"type": kind, "status": "True", "message": "backoff"}]}
            }))
            .unwrap()
        };
        assert_eq!(job_state(Some(&job("Complete"))), JobState::Complete);
        assert_eq!(
            job_state(Some(&job("Failed"))),
            JobState::Failed("backoff".to_owned())
        );
        assert!(matches!(
            job_state(Some(&job("Suspended"))),
            JobState::Running(_)
        ));
        assert!(matches!(job_state(None), JobState::Failed(_)));
    }

    /// Given an ACME issuer whose account has not registered, or that has no status yet, when the
    /// Job waits for it, then it waits only while the cluster can reach the ACME server.
    #[test]
    fn an_acme_issuer_waits_for_registration_only_when_asked() {
        let issuer = ObjectRef {
            api_version: "cert-manager.io/v1".to_owned(),
            kind: "ClusterIssuer".to_owned(),
            namespace: None,
            name: "letsencrypt".to_owned(),
        };
        let listed = objects(&json!({"apiVersion": "v1", "kind": "List", "items": [{
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "letsencrypt"},
            "spec": {"acme": {"server": "https://acme.example.test"}},
            "status": {"conditions": [{"type": "Ready", "status": "False", "reason": "Pending"}]},
        }]}));
        assert!(matches!(
            read(
                std::slice::from_ref(&issuer),
                "",
                &listed,
                true,
                Timestamp::UNIX_EPOCH
            ),
            Read::Waiting(_)
        ));
        assert!(matches!(
            read(
                std::slice::from_ref(&issuer),
                "",
                &listed,
                false,
                Timestamp::UNIX_EPOCH
            ),
            Read::Current
        ));
        let new = objects(&json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": "letsencrypt"},
            "spec": {"acme": {"server": "https://acme.example.test"}},
        }));
        assert!(matches!(
            read(&[issuer], "", &new, true, Timestamp::UNIX_EPOCH),
            Read::Waiting(_)
        ));
    }

    #[test]
    fn objects_are_read_by_kind_and_namespace() {
        let role = ObjectRef {
            api_version: "rbac.authorization.k8s.io/v1".to_owned(),
            kind: "Role".to_owned(),
            namespace: Some("kube-system".to_owned()),
            name: "leader".to_owned(),
        };
        assert_eq!(
            queries(&[web(), role], "app"),
            [
                ("Deployment.v1.apps".to_owned(), "app", vec!["web"]),
                (
                    "Role.v1.rbac.authorization.k8s.io".to_owned(),
                    "kube-system",
                    vec!["leader"]
                ),
            ]
        );
    }

    #[test]
    fn a_deployment_with_its_replicas_ready_in_the_release_namespace_is_current() {
        let listed = objects(&json!({"apiVersion": "v1", "kind": "List",
                                     "items": [deployment(1)]}));
        assert_eq!(
            read(&[web()], "app", &listed, true, Timestamp::UNIX_EPOCH),
            Read::Current
        );
    }

    #[test]
    fn an_object_not_ready_or_not_found_waits_with_its_reason() {
        let listed = objects(&deployment(0));
        let Read::Waiting(pending) = read(&[web()], "app", &listed, true, Timestamp::UNIX_EPOCH)
        else {
            panic!("not waiting");
        };
        assert_eq!(pending[0].0, web());
        assert_ne!(pending[0].1, "");
        assert_eq!(
            read(
                &[web()],
                "app",
                &found(b"").unwrap(),
                true,
                Timestamp::UNIX_EPOCH
            ),
            Read::Waiting(vec![(web(), "not found".to_owned())])
        );
    }

    #[test]
    fn an_object_of_another_namespace_is_not_the_one_expected() {
        let listed = objects(&deployment(1));
        assert_eq!(
            read(&[web()], "other", &listed, true, Timestamp::UNIX_EPOCH),
            Read::Waiting(vec![(web(), "not found".to_owned())])
        );
    }
}
