#![expect(
    clippy::disallowed_types,
    reason = "the cases are objects as JSON, the shape the API server gives"
)]

use std::collections::BTreeMap;

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::Node;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{FieldsV1, ManagedFieldsEntry};
use serde_json::json;

use super::*;
use crate::cluster::fake::{FakeCluster, ready};
use crate::facts::facts;
use crate::install::fixture::{fixed_bytes, manifests, snapshot};
use crate::job::{ReleaseSpec, Step};

fn object(value: Value) -> DynamicObject {
    serde_json::from_value(value).unwrap()
}

fn served(
    group: &str,
    version: &str,
    resource: &str,
    kind: &str,
    namespaced: bool,
) -> ServedResource {
    ServedResource {
        group: group.to_owned(),
        version: version.to_owned(),
        resource: resource.to_owned(),
        kind: kind.to_owned(),
        namespaced,
        verbs: ["get", "list", "patch", "delete"]
            .map(str::to_owned)
            .to_vec(),
    }
}

/// A k3s cluster with one node and helm-controller's `HelmChartConfig` CRD, with
/// `spec.values` when `config_values`.
fn k3s(config_values: bool) -> FakeCluster {
    k3s_serving(config_values, Vec::new())
}

/// [`k3s`], which serves `extra` too.
fn k3s_serving(config_values: bool, extra: Vec<ServedResource>) -> FakeCluster {
    let cluster = FakeCluster::new(
        "v1.36.5+k3s1",
        [
            served("", "v1", "namespaces", "Namespace", false),
            served("", "v1", "secrets", "Secret", true),
            served("", "v1", "nodes", "Node", false),
            served("apps", "v1", "deployments", "Deployment", true),
            served("batch", "v1", "jobs", "Job", true),
            served("helm.cattle.io", "v1", "helmcharts", "HelmChart", true),
            served(
                "helm.cattle.io",
                "v1",
                "helmchartconfigs",
                "HelmChartConfig",
                true,
            ),
            served(
                "apiextensions.k8s.io",
                "v1",
                "customresourcedefinitions",
                "CustomResourceDefinition",
                false,
            ),
        ]
        .into_iter()
        .chain(extra)
        .collect(),
    );
    cluster.put(
        &erase::<Namespace>(),
        object(
            json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": "kube-system"}}),
        ),
    );
    cluster.put(
        &erase::<Node>(),
        object(json!({"apiVersion": "v1", "kind": "Node",
                      "metadata": {"name": "a", "labels": {"kubernetes.io/arch": "amd64"}}})),
    );
    let spec = if config_values {
        json!({"type": "object", "properties": {"values": {"type": "object"}}})
    } else {
        json!({"type": "object", "properties": {"valuesContent": {"type": "string"}}})
    };
    cluster.put(
        &erase::<CustomResourceDefinition>(),
        object(json!({
            "apiVersion": "apiextensions.k8s.io/v1", "kind": "CustomResourceDefinition",
            "metadata": {"name": "helmchartconfigs.helm.cattle.io"},
            "spec": {
                "group": "helm.cattle.io", "scope": "Namespaced",
                "names": {"plural": "helmchartconfigs", "kind": "HelmChartConfig"},
                "versions": [{"name": "v1", "served": true, "storage": true,
                              "schema": {"openAPIV3Schema": {"type": "object",
                                         "properties": {"spec": spec}}}}],
            },
        })),
    );
    cluster
}

/// The plan of `action` on `component`, on `cluster` as it is now.
fn plan(
    cluster: &FakeCluster,
    action: Action,
    component: &str,
    given: &Values,
) -> Result<Plan, PlanError> {
    plan_taking_over(cluster, action, component, given, &[])
}

/// [`plan`], which takes over the fields of `take_over`.
fn plan_taking_over(
    cluster: &FakeCluster,
    action: Action,
    component: &str,
    given: &Values,
    take_over: &[Place],
) -> Result<Plan, PlanError> {
    let snapshot = snapshot();
    let facts = ready(facts(cluster)).map_err(read_error("the facts"))?;
    let (labels, extra) = (BTreeMap::new(), BTreeMap::new());
    let world = World::new(
        &snapshot,
        &facts,
        &labels,
        &extra,
        &|_, _, _, _| None,
        Timestamp::UNIX_EPOCH,
    );
    let request = Request {
        action,
        component,
        given,
        manifests: &manifests(),
        take_over,
    };
    let mut random = fixed_bytes;
    let planned = world.plan(cluster, &request, &mut random);
    // A server plans on a multi-threaded runtime.
    send(&planned);
    ready(planned)
}

const fn send<T: Send>(_: &T) {}

/// Writes the objects of the steps of `components`, as the caller sends them, and installs
/// each `HelmChart` as helm-controller does: its Job completes.
fn write(cluster: &FakeCluster, plan: &Plan, components: &[&str]) {
    let writes = plan
        .steps
        .iter()
        .filter(|s| components.contains(&s.component.as_str()))
        .flat_map(|s| &s.writes);
    for write in writes {
        // A kind the cluster does not serve, as a CRD of a chart, is not written.
        let Some(place) = write.place.as_ref() else {
            continue;
        };
        assert_ne!(write.op, Op::Delete(None));
        let mut object = write.object.clone();
        if place.resource.kind == HelmChart::KIND {
            let job = format!("helm-install-{}", place.name);
            object.data["status"] = json!({"jobName": job});
            cluster.put(
                &erase::<Job>(),
                self::object(json!({
                    "apiVersion": "batch/v1", "kind": "Job",
                    "metadata": {"name": job, "namespace": CHART_NAMESPACE,
                                 "creationTimestamp": "2026-12-01T00:00:00Z"},
                    "status": {"conditions": [{"type": "Complete", "status": "True"}]},
                })),
            );
        }
        cluster.put(&place.resource, object);
    }
}

/// An available Deployment, as the Deployment controller reports it.
fn deployment(namespace: &str, name: &str) -> DynamicObject {
    object(json!({
        "apiVersion": "apps/v1", "kind": "Deployment",
        "metadata": {"name": name, "namespace": namespace},
        "spec": {"replicas": 1},
        "status": {
            "observedGeneration": 1, "replicas": 1, "updatedReplicas": 1,
            "readyReplicas": 1, "availableReplicas": 1,
            "conditions": [{"type": "Available", "status": "True"}],
        },
    }))
}

fn progress_of(plan: &Plan, component: &str) -> Vec<Progress> {
    (plan.steps.iter())
        .filter(|s| s.component == component)
        .map(|s| s.progress.clone())
        .collect()
}

/// Given KEDA's steps written and its Deployments not there yet, when the add-on that needs it
/// is planned, then the plan is held: KEDA's checks wait and the add-on's step is not written.
/// Once the Deployments are available, the hold ends and the add-on's step is next.
#[test]
fn a_step_waits_for_the_health_checks_of_the_component_it_needs() {
    let cluster = k3s(true);
    let first = plan(
        &cluster,
        Action::Install,
        "keda-http-add-on",
        &Values::new(),
    )
    .unwrap();
    assert_eq!(first.components, ["keda", "keda-http-add-on"]);
    // Nothing is written: the first step is next, so nothing holds it.
    assert!(!first.held);
    assert!(first.checks.iter().all(|c| c.progress == Progress::Pending));

    write(&cluster, &first, &["keda"]);
    let held = plan(
        &cluster,
        Action::Install,
        "keda-http-add-on",
        &Values::new(),
    )
    .unwrap();
    assert!(
        progress_of(&held, "keda")
            .iter()
            .all(|p| *p == Progress::Ready)
    );
    let checks: Vec<(&str, &str, &Progress)> = (held.checks.iter())
        .map(|c| (c.component.as_str(), c.name.as_str(), &c.progress))
        .collect();
    assert_eq!(
        checks,
        [
            ("keda", "operator", &Progress::Waiting),
            ("keda", "webhook", &Progress::Waiting),
        ]
    );
    assert_eq!(progress_of(&held, "keda-http-add-on"), [Progress::Pending]);
    assert!(held.held);
    assert!(!held.done);

    for name in ["keda-operator", "keda-admission-webhooks"] {
        cluster.put(&erase::<Deployment>(), deployment("keda", name));
    }
    let next = plan(
        &cluster,
        Action::Install,
        "keda-http-add-on",
        &Values::new(),
    )
    .unwrap();
    assert!(next.checks.iter().all(|c| c.progress == Progress::Ready));
    assert_eq!(progress_of(&next, "keda-http-add-on"), [Progress::Pending]);
    assert!(!next.held);
}

/// Given the add-on installed, when KEDA's removal is planned, then it is refused: the add-on
/// still needs it.
#[test]
fn a_removal_is_refused_while_another_component_needs_it() {
    let cluster = k3s(true);
    let install = plan(
        &cluster,
        Action::Install,
        "keda-http-add-on",
        &Values::new(),
    )
    .unwrap();
    write(&cluster, &install, &["keda", "keda-http-add-on"]);
    assert_eq!(
        plan(&cluster, Action::Remove, "keda", &Values::new()),
        Err(PlanError::NeededBy {
            component: "keda".to_owned(),
            needing: vec!["keda-http-add-on".to_owned()],
        })
    );
    // Without the add-on, nothing needs KEDA.
    let add_on = plan(&cluster, Action::Remove, "keda-http-add-on", &Values::new()).unwrap();
    assert!(add_on.ours);
}

/// Given discovery that still lists the add-on's CRD, when the CRD is gone by the time its
/// objects are listed and the list answers `404`, then the removal has no users to refuse it.
#[test]
fn a_removal_finds_no_users_of_a_crd_that_is_gone() {
    let httpscaledobjects = served(
        "http.keda.sh",
        "v1alpha1",
        "httpscaledobjects",
        "HTTPScaledObject",
        true,
    );
    let cluster = k3s_serving(true, vec![httpscaledobjects]);
    let install = plan(
        &cluster,
        Action::Install,
        "keda-http-add-on",
        &Values::new(),
    )
    .unwrap();
    write(&cluster, &install, &["keda", "keda-http-add-on"]);
    cluster.drop_api(&ApiResource {
        group: "http.keda.sh".to_owned(),
        version: "v1alpha1".to_owned(),
        api_version: "http.keda.sh/v1alpha1".to_owned(),
        kind: "HTTPScaledObject".to_owned(),
        plural: "httpscaledobjects".to_owned(),
    });
    let removal = plan(&cluster, Action::Remove, "keda-http-add-on", &Values::new()).unwrap();
    assert!(removal.ours);
}

/// Given `crowdsec` installed with its values in Traefik's chart, when its removal is planned,
/// then Traefik's chart is first written again without them, then `crowdsec`'s objects are
/// deleted with the `uid` read and no `resourceVersion`, and the plan lists what stays.
#[test]
fn a_removal_writes_the_target_again_deletes_and_lists_the_leftovers() {
    let cluster = k3s(true);
    let install = plan(&cluster, Action::Install, "crowdsec", &Values::new()).unwrap();
    let components: Vec<&str> = install.components.iter().map(String::as_str).collect();
    write(&cluster, &install, &components);

    let removal = plan(&cluster, Action::Remove, "crowdsec", &Values::new()).unwrap();
    let first = removal.steps.first().unwrap();
    assert_eq!(
        (first.component.as_str(), first.release.as_str()),
        ("traefik", "traefik")
    );
    assert_eq!(first.progress, Progress::Pending);
    assert!(
        first
            .writes
            .iter()
            .all(|w| w.op == Op::Apply { force: false })
    );
    let deletes: Vec<&Write> = removal
        .steps
        .iter()
        .skip(1)
        .flat_map(|s| &s.writes)
        .collect();
    assert_ne!(deletes.len(), 0);
    for write in deletes {
        let place = write.place.as_ref().unwrap();
        let found = cluster
            .object(&place.resource, place.namespace.as_deref(), &place.name)
            .unwrap();
        let Op::Delete(Some(preconditions)) = &write.op else {
            panic!("{} {} is not deleted", place.resource.kind, place.name);
        };
        assert_eq!(preconditions.uid, found.metadata.uid);
        assert_eq!(preconditions.resource_version, None);
        assert_ne!(place.resource.kind, Namespace::KIND);
    }
    for leftover in [
        "persistentvolumeclaims",
        "crowdsec/crowdsec-bouncer-key",
        "crowdsec/crowdsec-lapi",
    ] {
        assert!(
            removal.leftovers.iter().any(|l| l == leftover),
            "{leftover} in {:?}",
            removal.leftovers
        );
    }
    assert!(removal.ours);
    assert!(!removal.done);
}

/// The person's layer for Velero's release.
fn velero_given() -> Values {
    let velero = &snapshot().components["velero"];
    let release = velero
        .declaration
        .release("velero")
        .unwrap()
        .helm()
        .unwrap();
    let mut item = release.values["configuration"]["backupStorageLocation"][0].clone();
    item["bucket"] = json!("backups");
    item["config"]["s3Url"] = json!("https://minio.minio:9000");
    let Value::Object(layer) = json!({"configuration": {"backupStorageLocation": [item]}}) else {
        unreachable!()
    };
    Values::from([(
        "velero".to_owned(),
        Settings {
            releases: BTreeMap::from([("velero".to_owned(), layer)]),
            secrets: BTreeMap::from([(
                "velero/velero-credentials/cloud".to_owned(),
                "[default]\naws_access_key_id=a\n".to_owned(),
            )]),
        },
    )])
}

/// Given a layer the person sets, when the install is planned, then the layer's
/// `HelmChartConfig` is the one write sent as the settings field manager, forced, and every
/// other write is a plain apply. A cluster whose `HelmChartConfig` has no `spec.values` is
/// refused.
#[test]
fn the_layer_is_the_one_forced_write() {
    let cluster = k3s(true);
    let install = plan(&cluster, Action::Install, "velero", &velero_given()).unwrap();
    let ops: Vec<(String, &Op)> = (install.steps.iter())
        .flat_map(|s| &s.writes)
        .map(|w| {
            (
                format!(
                    "{}/{}",
                    kind(&w.object),
                    w.object.metadata.name.clone().unwrap()
                ),
                &w.op,
            )
        })
        .collect();
    let settings: Vec<&str> = (ops.iter())
        .filter(|(_, op)| **op == Op::ApplySettings)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(settings, ["HelmChartConfig/velero"]);
    assert!(
        ops.iter()
            .all(|(_, op)| matches!(op, Op::Apply { force: false } | Op::ApplySettings))
    );
    assert!(ops.iter().any(|(name, _)| name == "HelmChart/velero"));

    assert_eq!(
        plan(&k3s(false), Action::Install, "velero", &velero_given()),
        Err(PlanError::NoConfigValues)
    );
}

/// Given an install whose caller takes over the fields of Velero's `HelmChart`, when it is
/// planned, then that write is forced, and its other writes are not.
#[test]
fn only_the_places_taken_over_are_forced() {
    let cluster = k3s(true);
    let first = plan(&cluster, Action::Install, "velero", &velero_given()).unwrap();
    let chart = (first.steps.iter())
        .flat_map(|s| &s.writes)
        .filter_map(|w| w.place.clone())
        .find(|p| p.resource.kind == HelmChart::KIND && p.name == "velero")
        .unwrap();

    let taken = std::slice::from_ref(&chart);
    let install =
        plan_taking_over(&cluster, Action::Install, "velero", &velero_given(), taken).unwrap();
    let forced: Vec<&Place> = (install.steps.iter())
        .flat_map(|s| &s.writes)
        .filter(|w| w.op == Op::Apply { force: true })
        .filter_map(|w| w.place.as_ref())
        .collect();
    assert_eq!(forced, [&chart]);
}

/// Given VictoriaLogs, whose `logs` release is inline with a `storageClass` input, when its
/// install is planned, then the release's settings are marked inline and their schema is the
/// inputs' JSON Schema, which takes no other value.
#[test]
fn an_inline_release_has_the_schema_of_its_inputs() {
    let vlsingle = served(
        "operator.victoriametrics.com",
        "v1",
        "vlsingles",
        "VLSingle",
        true,
    );
    let cluster = k3s_serving(true, vec![vlsingle]);
    let install = plan(&cluster, Action::Install, "victoria-logs", &Values::new()).unwrap();
    let logs = (install.settings.iter())
        .find(|r| r.component == "victoria-logs" && r.release == "logs")
        .unwrap();
    assert!(logs.inline);
    assert_eq!(logs.schema["type"], "object");
    assert_eq!(logs.schema["additionalProperties"], false);
    let storage_class = &logs.schema["properties"]["storageClass"];
    assert_eq!(storage_class["type"], "string");
    assert!(storage_class["description"].is_string());
    assert!(
        (install.settings.iter())
            .filter(|r| r.release != "logs")
            .all(|r| !r.inline)
    );
}

/// Given VictoriaLogs written with a storage class, when its install is planned again without
/// one, then the plan reads the value back from the object's annotation and writes no new layer.
#[test]
fn an_inline_release_keeps_its_inputs_from_the_annotation() {
    let vlsingle = served(
        "operator.victoriametrics.com",
        "v1",
        "vlsingles",
        "VLSingle",
        true,
    );
    let cluster = k3s_serving(true, vec![vlsingle]);
    let mut given = Values::new();
    given
        .entry("victoria-logs".to_owned())
        .or_default()
        .releases
        .insert(
            "logs".to_owned(),
            Map::from_iter([("storageClass".to_owned(), json!("fast"))]),
        );
    let first = plan(&cluster, Action::Install, "victoria-logs", &given).unwrap();
    write(&cluster, &first, &["victoria-logs"]);

    let again = plan(&cluster, Action::Install, "victoria-logs", &Values::new()).unwrap();
    let logs = (again.settings.iter())
        .find(|r| r.component == "victoria-logs" && r.release == "logs")
        .unwrap();
    assert_eq!(logs.layer["storageClass"], "fast");
    assert!(!logs.write);
}

/// Given an install, when its files are listed, then they are the manifest releases of the
/// components it installs.
#[test]
fn the_downloads_are_the_files_of_the_manifest_releases() {
    let cluster = k3s(true);
    let snapshot = snapshot();
    let facts = ready(facts(&cluster)).unwrap();
    let (labels, extra) = (BTreeMap::new(), BTreeMap::new());
    let world = World::new(
        &snapshot,
        &facts,
        &labels,
        &extra,
        &|_, _, _, _| None,
        Timestamp::UNIX_EPOCH,
    );
    let urls = |action, id| -> Vec<String> {
        (world.downloads(action, id).unwrap().into_iter())
            .map(|d| d.url)
            .collect()
    };
    assert!(
        urls(Action::Install, "traefik")
            .iter()
            .any(|u| u.ends_with("/standard-install.yaml"))
    );
    assert_eq!(urls(Action::Install, "keda"), Vec::<String>::new());
}

/// Given `cloudnative-pg` with its operator release written by the engine and its Barman Cloud
/// plugin installed with `helm`, when the install is planned again, then it is refused: the
/// engine's `HelmChart` would take over the release, and a removal would uninstall it.
#[test]
fn a_release_installed_elsewhere_is_refused_when_another_release_is_ours() {
    let cluster = k3s(true);
    let id = "cloudnative-pg";
    let mut install = plan(&cluster, Action::Install, id, &Values::new()).unwrap();
    install
        .steps
        .retain(|s| s.component != id || s.release != "plugin-barman-cloud");
    let components: Vec<&str> = install.components.iter().map(String::as_str).collect();
    write(&cluster, &install, &components);
    assert!(plan(&cluster, Action::Install, id, &Values::new()).is_ok());

    cluster.put(
        &erase::<Secret>(),
        object(json!({
            "apiVersion": "v1", "kind": "Secret",
            "metadata": {"name": "sh.helm.release.v1.plugin-barman-cloud.v1",
                         "namespace": "cnpg-system",
                         "labels": {"owner": "helm", "name": "plugin-barman-cloud"}},
        })),
    );
    assert_eq!(
        plan(&cluster, Action::Install, id, &Values::new()),
        Err(PlanError::ReleaseElsewhere(id.to_owned()))
    );
    assert_eq!(
        try_component_jobs(&cluster, id, &Values::new()).map(|_| ()),
        Err(PlanError::ReleaseElsewhere(id.to_owned()))
    );
}

/// Given a `VLSingle` that someone else made with the name of VictoriaLogs' inline object, when
/// VictoriaLogs' Jobs are planned, then they are refused, as the install is.
#[test]
fn a_job_is_refused_when_an_inline_object_is_someone_elses() {
    let vlsingle = served(
        "operator.victoriametrics.com",
        "v1",
        "vlsingles",
        "VLSingle",
        true,
    );
    let cluster = k3s_serving(true, vec![vlsingle]);
    cluster.put(
        &ApiResource::from_gvk_with_plural(
            &kube_core::GroupVersionKind::gvk("operator.victoriametrics.com", "v1", "VLSingle"),
            "vlsingles",
        ),
        object(
            json!({"apiVersion": "operator.victoriametrics.com/v1", "kind": "VLSingle",
                      "metadata": {"name": "victoria-logs", "namespace": "observability"}}),
        ),
    );
    assert!(matches!(
        try_component_jobs(&cluster, "victoria-logs", &Values::new()),
        Err(PlanError::Foreign { .. })
    ));
}

const BREAKS_RESTRICTED: &str = "existing pods in namespace \"cert-manager\" violate the new \
                                 PodSecurity enforce level \"restricted:latest\"";

/// The plan of cert-manager's install on a cluster whose `cert-manager` namespace has `labels`,
/// and whose dry run of that namespace warns with `warnings`: the namespace's write.
fn cert_manager_namespace(labels: &Value, warnings: &[&str]) -> Write {
    let cluster = k3s(true);
    cluster.put(
        &erase::<Namespace>(),
        object(json!({"apiVersion": "v1", "kind": "Namespace",
                      "metadata": {"name": "cert-manager", "labels": labels}})),
    );
    cluster.warn_apply(
        &erase::<Namespace>(),
        None,
        "cert-manager",
        warnings.iter().map(|w| (*w).to_owned()).collect(),
    );
    let plan = plan(&cluster, Action::Install, "cert-manager", &Values::new()).unwrap();
    plan.steps
        .iter()
        .flat_map(|s| &s.writes)
        .find(|w| {
            kind(&w.object) == Namespace::KIND
                && w.object.metadata.name.as_deref() == Some("cert-manager")
        })
        .unwrap()
        .clone()
}

/// Given a `cert-manager` namespace without a level whose Pods break `restricted`, when
/// cert-manager's Job is planned, then the Job leaves the namespace without a level, as the
/// install step does.
#[test]
fn a_job_keeps_the_level_of_a_namespace_whose_pods_break_the_declared_one() {
    let cluster = k3s(true);
    cluster.put(
        &erase::<Namespace>(),
        object(json!({"apiVersion": "v1", "kind": "Namespace",
                      "metadata": {"name": "cert-manager"}})),
    );
    cluster.warn_apply(
        &erase::<Namespace>(),
        None,
        "cert-manager",
        vec![BREAKS_RESTRICTED.to_owned()],
    );
    let jobs = component_jobs(&cluster, "cert-manager", &Values::new());
    let namespace = jobs
        .iter()
        .flat_map(|j| &j.objects)
        .find(|d| {
            kind(&d.object) == Namespace::KIND
                && d.object.metadata.name.as_deref() == Some("cert-manager")
        })
        .unwrap();
    let labels = namespace.object.metadata.labels.clone().unwrap_or_default();
    assert_eq!(labels.get(Level::ENFORCE), None);
}

fn enforce(write: &Write) -> Option<&str> {
    let labels = write.object.metadata.labels.as_ref()?;
    labels.get(Level::ENFORCE).map(String::as_str)
}

/// Given a `privileged` namespace whose Pods break `restricted`, when cert-manager's install is
/// planned, then the namespace keeps `privileged` and its write shows the warnings.
#[test]
fn a_namespace_whose_pods_break_the_declared_level_keeps_its_level() {
    let warnings = [BREAKS_RESTRICTED, "agent-x2k: hostPath volumes"];
    let write = cert_manager_namespace(&json!({Level::ENFORCE: "privileged"}), &warnings);
    assert_eq!(write.warnings, warnings);
    assert_eq!(enforce(&write), Some("privileged"));
}

/// Given a namespace whose `enforce` label another manager owns, when cert-manager's install is
/// planned, then the namespace's warning dry run is forced, so a field conflict does not hide the
/// warnings that keep its level.
#[test]
fn the_namespace_warning_dry_run_is_forced() {
    let cluster = k3s(true);
    cluster.put(
        &erase::<Namespace>(),
        object(json!({"apiVersion": "v1", "kind": "Namespace",
                      "metadata": {"name": "cert-manager",
                                   "labels": {Level::ENFORCE: "privileged"}}})),
    );
    plan(&cluster, Action::Install, "cert-manager", &Values::new()).unwrap();
    let dry_runs: Vec<_> = cluster
        .writes()
        .into_iter()
        .filter(|w| w.kind == Namespace::KIND && w.name == "cert-manager" && w.dry_run)
        .collect();
    assert!(
        matches!(dry_runs.as_slice(), [_, ..]) && dry_runs.iter().all(|w| w.force),
        "{dry_runs:?}"
    );
}

/// Given a `privileged` namespace whose Pods meet `restricted`, when cert-manager's install is
/// planned, then the namespace gets `restricted`, the level cert-manager declares.
#[test]
fn a_namespace_whose_pods_meet_the_declared_level_gets_it() {
    let write = cert_manager_namespace(&json!({Level::ENFORCE: "privileged"}), &[]);
    assert_eq!(write.warnings, Vec::<String>::new());
    assert_eq!(enforce(&write), Some("restricted"));
}

/// Given a namespace with no `enforce` label whose Pods break `restricted`, when cert-manager's
/// install is planned, then the namespace's write shows the warning and sets no `enforce` level,
/// and no other write has a warning.
#[test]
fn the_plan_shows_what_a_namespace_change_warns_about() {
    let write = cert_manager_namespace(&json!({}), &[BREAKS_RESTRICTED]);
    assert_eq!(write.warnings, [BREAKS_RESTRICTED]);
    assert_eq!(enforce(&write), None);
}

/// Given Gateway API's `HTTPRoute` CRD from another installation at `version`, the plan of
/// Traefik's install.
fn traefik_with_gateway_api(version: &str) -> Result<Plan, PlanError> {
    let cluster = k3s(true);
    cluster.put(
        &erase::<CustomResourceDefinition>(),
        object(json!({
            "apiVersion": "apiextensions.k8s.io/v1", "kind": "CustomResourceDefinition",
            "metadata": {"name": "httproutes.gateway.networking.k8s.io",
                         "annotations": {"gateway.networking.k8s.io/bundle-version": version}},
        })),
    );
    plan(&cluster, Action::Install, "traefik", &Values::new())
}

/// Given Gateway API CRDs from another installation, older than the ones Traefik's release
/// brings, when Traefik's install is planned, then it is refused with the CRD and both versions.
/// The same or a newer version leaves the CRD release out.
#[test]
fn a_skipped_release_with_older_crds_is_refused() {
    assert_eq!(
        traefik_with_gateway_api("v1.5.1"),
        Err(PlanError::OlderCrd {
            component: "traefik".to_owned(),
            crd: "httproutes.gateway.networking.k8s.io".to_owned(),
            found: "v1.5.1".to_owned(),
            needed: "v1.6.3".to_owned(),
        })
    );
    for version in ["v1.6.3", "v1.7.0"] {
        let plan = traefik_with_gateway_api(version).unwrap();
        assert!(
            plan.steps.iter().all(|s| s.release != "gateway-api-crds"),
            "{version}"
        );
    }
}

/// Given an add-on that needs KEDA on a cluster without it, when its Jobs are planned, then
/// KEDA's Job comes first and the add-on's Job waits for it, so the caller starts both at once.
#[test]
fn the_job_of_a_component_waits_for_the_jobs_of_the_components_it_needs() {
    let jobs = component_jobs(&k3s(true), "keda-http-add-on", &Values::new());
    let order: Vec<(&str, &[String])> = jobs
        .iter()
        .map(|j| (j.component.as_str(), j.spec.after.as_slice()))
        .collect();
    assert_eq!(
        order,
        [
            ("keda", &[][..]),
            ("keda-http-add-on", &["component-keda".to_owned()][..])
        ]
    );
    let add_on = &jobs[1].job;
    let argument = &add_on
        .spec
        .as_ref()
        .unwrap()
        .template
        .spec
        .as_ref()
        .unwrap()
        .containers[0]
        .args
        .as_ref()
        .unwrap()[0];
    let spec: crate::job::Spec = serde_json::from_str(argument).unwrap();
    assert_eq!(spec, jobs[1].spec);
}

/// Given KEDA's Job Complete and its Deployments not there yet, when the caller reads KEDA's
/// health, then its checks wait, and pass once the Deployments are available.
#[test]
fn the_health_of_a_component_is_read_as_after_its_releases() {
    let cluster = k3s(true);
    let health = || {
        let snapshot = snapshot();
        let facts = ready(facts(&cluster)).unwrap();
        let (labels, extra) = (BTreeMap::new(), BTreeMap::new());
        let world = World::new(
            &snapshot,
            &facts,
            &labels,
            &extra,
            &|_, _, _, _| None,
            Timestamp::UNIX_EPOCH,
        );
        let checks = ready(world.health(&cluster, "keda")).unwrap();
        checks.into_iter().map(|c| c.progress).collect::<Vec<_>>()
    };
    assert_eq!(health(), [Progress::Waiting, Progress::Waiting]);
    for name in ["keda-operator", "keda-admission-webhooks"] {
        cluster.put(&erase::<Deployment>(), deployment("keda", name));
    }
    assert_eq!(health(), [Progress::Ready, Progress::Ready]);
}

const TARGET: JobTarget<'static> = JobTarget {
    namespace: "zeabur-components",
    service_account: "zeabur-component-job",
    image: "ghcr.io/zeabur-oss/catalog-job@sha256:0123",
};

/// The Jobs that install `component` on `cluster` as it is now.
fn component_jobs(cluster: &FakeCluster, component: &str, given: &Values) -> Vec<ComponentJob> {
    try_component_jobs(cluster, component, given).unwrap()
}

/// The Jobs that install `component`, or why the plan refuses them.
fn try_component_jobs(
    cluster: &FakeCluster,
    component: &str,
    given: &Values,
) -> Result<Vec<ComponentJob>, PlanError> {
    let snapshot = snapshot();
    let facts = ready(facts(cluster)).map_err(read_error("the facts"))?;
    let (labels, extra) = (BTreeMap::new(), BTreeMap::new());
    let world = World::new(
        &snapshot,
        &facts,
        &labels,
        &extra,
        &|_, _, _, _| None,
        Timestamp::UNIX_EPOCH,
    );
    let request = Request {
        action: Action::Install,
        component,
        given,
        manifests: &manifests(),
        take_over: &[],
    };
    let mut random = fixed_bytes;
    ready(world.component_jobs(cluster, &request, &TARGET, &mut random))
}

/// The text of `key` of the Secret `name` that `planned` writes, with its field manager.
fn secret_text<'a>(planned: &'a ComponentJob, name: &str, key: &str) -> (String, &'a str) {
    let desired = planned
        .objects
        .iter()
        .find(|d| {
            kind(&d.object) == Secret::KIND && d.object.metadata.name.as_deref() == Some(name)
        })
        .unwrap_or_else(|| panic!("no Secret {name}"));
    let data = &desired.object.data["data"][key];
    let bytes: ByteString = serde_json::from_value(data.clone()).unwrap();
    (String::from_utf8(bytes.0).unwrap(), desired.field_manager)
}

/// Given a layer the person sets for Velero, when its Job is planned, then the layer is its
/// Person Secret, written as the settings field manager, and `helm upgrade` reads it after the
/// Catalog Secret and before the Overrides Secret.
#[test]
fn the_person_layer_is_a_values_file_after_the_catalog_values() {
    let jobs = component_jobs(&k3s(true), "velero", &velero_given());
    let velero = jobs.iter().find(|j| j.component == "velero").unwrap();
    let (person, manager) = secret_text(velero, "velero-velero-person", VALUES_KEY);
    assert!(person.contains("s3Url: https://minio.minio:9000"));
    assert_eq!(manager, SETTINGS_FIELD_MANAGER);
    let ReleaseSpec::Helm(chart) = &velero.spec.releases[0] else {
        panic!("{:?}", velero.spec.releases[0]);
    };
    assert_eq!(
        chart.values,
        [
            "/values/velero/velero/catalog.yaml",
            "/values/velero/velero/person.yaml",
            "/values/velero/velero/overrides.yaml"
        ]
    );
}

/// Given Velero's Job started with the person's layer, when Velero is planned again with nothing
/// given, then the layer is read back from its Person Secret, which needs no write.
#[test]
fn the_person_layer_is_read_back_from_its_secret() {
    let cluster = k3s(true);
    let namespaces = erase::<Namespace>();
    cluster.put(
        &namespaces,
        DynamicObject::new("zeabur-components", &namespaces),
    );
    let first = component_jobs(&cluster, "velero", &velero_given());
    for planned in &first {
        ready(crate::job::start(&cluster, planned, false)).unwrap();
    }
    let again = component_jobs(&cluster, "velero", &Values::new());
    let velero = again.iter().find(|j| j.component == "velero").unwrap();
    let names: Vec<_> = (velero.objects.iter())
        .filter_map(|d| d.object.metadata.name.as_deref())
        .collect();
    assert!(!names.contains(&"velero-velero-person"), "{names:?}");
    let (catalog, _) = secret_text(velero, "velero-velero-catalog", VALUES_KEY);
    let (first, _) = secret_text(&first[0], "velero-velero-catalog", VALUES_KEY);
    assert_eq!(catalog, first);
}

/// Given Traefik installed, when `crowdsec`'s Job is planned, then it ends with Traefik's chart,
/// whose Catalog Secret holds the values `crowdsec` contributes.
#[test]
fn a_contributor_job_ends_with_the_upgrade_of_its_target() {
    let cluster = k3s(true);
    let install = plan(&cluster, Action::Install, "traefik", &Values::new()).unwrap();
    let components: Vec<&str> = install.components.iter().map(String::as_str).collect();
    write(&cluster, &install, &components);

    let jobs = component_jobs(&cluster, "crowdsec", &Values::new());
    let crowdsec = jobs.iter().find(|j| j.component == "crowdsec").unwrap();
    let last = crowdsec.spec.releases.last().unwrap();
    let ReleaseSpec::Helm(chart) = last else {
        panic!("{last:?}");
    };
    assert_eq!(
        (chart.component.as_str(), chart.name.as_str()),
        ("traefik", "traefik")
    );
    let (values, _) = secret_text(
        crowdsec,
        "component-crowdsec-traefik-traefik-catalog",
        VALUES_KEY,
    );
    assert!(values.contains("crowdsec-bouncer"));
    assert!(
        !crowdsec
            .objects
            .iter()
            .any(|d| d.object.metadata.name.as_deref() == Some("traefik-traefik-catalog")),
        "the contributor's Job changed the Secret that Traefik's own Job reads"
    );
}

/// Given `crowdsec` installed with its values in Traefik's chart, when its removal Job is
/// planned, then the Job first upgrades Traefik without them and then removes `crowdsec`'s
/// releases in reverse order.
#[test]
fn a_removal_job_upgrades_the_target_without_the_values_then_removes_in_reverse() {
    let cluster = k3s(true);
    let install = plan(&cluster, Action::Install, "crowdsec", &Values::new()).unwrap();
    let components: Vec<&str> = install.components.iter().map(String::as_str).collect();
    write(&cluster, &install, &components);

    let snapshot = snapshot();
    let facts = ready(facts(&cluster)).unwrap();
    let (labels, extra) = (BTreeMap::new(), BTreeMap::new());
    let world = World::new(
        &snapshot,
        &facts,
        &labels,
        &extra,
        &|_, _, _, _| None,
        Timestamp::UNIX_EPOCH,
    );
    let request = Request {
        action: Action::Remove,
        component: "crowdsec",
        given: &Values::new(),
        manifests: &manifests(),
        take_over: &[],
    };
    let removal = ready(world.component_removal_job(&cluster, &request, &TARGET)).unwrap();
    let upgraded: Vec<&str> = removal
        .spec
        .releases
        .iter()
        .map(ReleaseSpec::name)
        .collect();
    assert_eq!(upgraded, ["traefik"]);
    let (values, _) = secret_text(
        &removal,
        "component-crowdsec-traefik-traefik-catalog",
        VALUES_KEY,
    );
    assert!(!values.contains("crowdsec-bouncer"));
    let mut removed: Vec<&str> = removal.spec.remove.iter().map(ReleaseSpec::name).collect();
    removed.reverse();
    let releases: Vec<&str> = snapshot.components["crowdsec"]
        .declaration
        .releases
        .iter()
        .filter_map(Release::name)
        .collect();
    assert_eq!(removed, releases);

    let needed = Request {
        component: "traefik",
        ..request
    };
    assert!(matches!(
        ready(world.component_removal_job(&cluster, &needed, &TARGET)),
        Err(PlanError::NeededBy { .. })
    ));
}

/// The removal Job of `component` on `cluster` as it is now.
fn removal_job(cluster: &FakeCluster, component: &str) -> Result<ComponentJob, PlanError> {
    let snapshot = snapshot();
    let facts = ready(facts(cluster)).map_err(read_error("the facts"))?;
    let (labels, extra) = (BTreeMap::new(), BTreeMap::new());
    let world = World::new(
        &snapshot,
        &facts,
        &labels,
        &extra,
        &|_, _, _, _| None,
        Timestamp::UNIX_EPOCH,
    );
    let request = Request {
        action: Action::Remove,
        component,
        given: &Values::new(),
        manifests: &manifests(),
        take_over: &[],
    };
    ready(world.component_removal_job(cluster, &request, &TARGET))
}

/// Given a CloudNativePG `Cluster` of an app, when CloudNativePG's removal Job is planned, then
/// it is refused as in use.
#[test]
fn a_removal_job_is_refused_while_an_app_uses_the_custom_resources() {
    let clusters = served("postgresql.cnpg.io", "v1", "clusters", "Cluster", true);
    let cluster = k3s_serving(true, vec![clusters.clone()]);
    let resource = api_resource(&clusters);
    cluster.put(&resource, {
        let mut db = DynamicObject::new("db", &resource);
        db.metadata.namespace = Some("app".to_owned());
        db
    });
    let refused = removal_job(&cluster, "cloudnative-pg").unwrap_err();
    assert!(
        matches!(&refused, PlanError::InUse { users, .. } if users == &["Cluster app/db"]),
        "{refused:?}"
    );
}

/// Given Velero's chart installed by someone else, when Velero's removal Job is planned, then
/// it leaves the chart's release alone.
#[test]
fn a_removal_job_uninstalls_only_the_releases_the_engine_installed() {
    let cluster = k3s(true);
    let removal = removal_job(&cluster, "velero").unwrap();
    assert!(
        !removal
            .spec
            .remove
            .iter()
            .any(|r| matches!(r, ReleaseSpec::Helm(_))),
        "{:?}",
        removal.spec.remove
    );
}

/// Given `crowdsec`, whose keys are in two Secrets, when its removal Job is planned, then the Job
/// keeps each Secret once, so a prune by labels leaves them.
#[test]
fn a_removal_job_keeps_the_secrets_of_the_keys() {
    let removal = removal_job(&k3s(true), "crowdsec").unwrap();
    let kept: Vec<(Option<&str>, &str)> = (removal.spec.keep.iter())
        .map(|k| (k.namespace.as_deref(), k.name.as_str()))
        .collect();
    assert_eq!(
        kept,
        [
            (Some("crowdsec"), "crowdsec-bouncer-key"),
            (Some("crowdsec"), "crowdsec-lapi")
        ]
    );
}

/// Given the Traefik k3s packages, when `crowdsec`'s removal Job is planned, then Traefik's
/// `HelmChartConfig` without the bouncer is written before the Job, which waits for k3s to
/// install Traefik with it before it removes `crowdsec`.
#[test]
fn a_removal_job_waits_for_a_packaged_target_to_take_its_new_config() {
    let cluster = k3s(true);
    let charts = erase::<HelmChart>();
    cluster.put(
        &charts,
        serde_json::from_value(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
            "metadata": {"name": "traefik", "namespace": "kube-system"},
            "spec": {"chart": "https://%{KUBERNETES_API}%/static/charts/traefik-41.6.101+up41.6.1.tgz"}
        }))
        .unwrap(),
    );
    let removal = removal_job(&cluster, "crowdsec").unwrap();
    assert_eq!(removal.spec.settle, ["traefik"]);
    assert!(removal.objects.iter().any(|d| {
        kind(&d.object) == HelmChartConfig::KIND
            && d.object.metadata.name.as_deref() == Some("traefik")
    }));
    let argument = &removal
        .job
        .spec
        .as_ref()
        .unwrap()
        .template
        .spec
        .as_ref()
        .unwrap()
        .containers[0]
        .args
        .as_ref()
        .unwrap()[0];
    let spec: crate::job::Spec = serde_json::from_str(argument).unwrap();
    assert_eq!(spec.settle, ["traefik"]);
}

/// Given the Traefik k3s packages, with the `HelmChartConfig` an install of `crowdsec` labelled
/// as Traefik's, when Traefik's removal Job is planned, then it leaves the distribution's
/// `HelmChart` alone.
#[test]
fn a_removal_job_leaves_a_packaged_chart_with_an_engine_config() {
    let cluster = k3s(true);
    cluster.put(
        &erase::<HelmChart>(),
        serde_json::from_value(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
            "metadata": {"name": "traefik", "namespace": "kube-system"},
            "spec": {"chart": "https://%{KUBERNETES_API}%/static/charts/traefik-41.6.101+up41.6.1.tgz"}
        }))
        .unwrap(),
    );
    cluster.put(
        &erase::<HelmChartConfig>(),
        serde_json::from_value(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": "HelmChartConfig",
            "metadata": {"name": "traefik", "namespace": "kube-system", "labels": {
                MANAGED_BY: MANAGED_BY_ZEABUR, COMPONENT: "traefik",
            }},
            "spec": {"valuesContent": "logs: {}\n"}
        }))
        .unwrap(),
    );
    let removal = removal_job(&cluster, "traefik").unwrap();
    assert!(
        !removal
            .spec
            .remove
            .iter()
            .any(|r| matches!(r, ReleaseSpec::Helm(_))),
        "{:?}",
        removal.spec.remove
    );
}

/// A cluster with Velero installed through a `HelmChart`, before components had Jobs, with a
/// limit set on its `HelmChartConfig` by `kubectl`.
fn velero_by_helm_chart() -> FakeCluster {
    let cluster = k3s(true);
    let install = plan(&cluster, Action::Install, "velero", &velero_given()).unwrap();
    write(&cluster, &install, &["velero"]);
    let configs = erase::<HelmChartConfig>();
    let mut config = cluster
        .object(&configs, Some(CHART_NAMESPACE), "velero")
        .unwrap();
    config.data["spec"]["values"]["resources"] = json!({"limits": {"memory": "1Gi"}});
    config.metadata.managed_fields = Some(vec![
        ManagedFieldsEntry {
            manager: Some(SETTINGS_FIELD_MANAGER.to_owned()),
            operation: Some("Apply".to_owned()),
            fields_v1: Some(FieldsV1(
                json!({"f:spec": {"f:values": {"f:configuration": {}}}}),
            )),
            ..ManagedFieldsEntry::default()
        },
        ManagedFieldsEntry {
            manager: Some("kubectl".to_owned()),
            operation: Some("Apply".to_owned()),
            fields_v1: Some(FieldsV1(
                json!({"f:spec": {"f:values": {"f:resources": {"f:limits": {"f:memory": {}}}}}}),
            )),
            ..ManagedFieldsEntry::default()
        },
    ]);
    cluster.put(&configs, config);
    cluster
}

/// Given Velero installed through a `HelmChart`, when its Job is planned, then the Job takes the
/// release over from helm-controller first and deletes the `HelmChart` last, and what `kubectl`
/// set in the config is its Overrides Secret.
#[test]
fn a_job_takes_over_a_release_a_helm_chart_installed() {
    let cluster = velero_by_helm_chart();
    let jobs = component_jobs(&cluster, "velero", &Values::new());
    let velero = jobs.iter().find(|j| j.component == "velero").unwrap();
    let ReleaseSpec::Helm(chart) = &velero.spec.releases[0] else {
        panic!("{:?}", velero.spec.releases[0]);
    };
    assert_eq!(chart.helm_chart.as_deref(), Some("velero"));
    let steps = velero.spec.releases[0].steps();
    assert_eq!(steps.first(), Some(&Step::Adopt));
    assert_eq!(steps.last(), Some(&Step::Retire));
    let (overrides, _) = secret_text(velero, "velero-velero-overrides", VALUES_KEY);
    assert!(overrides.contains("memory: 1Gi"));
    assert!(!overrides.contains("configuration"));
    let (person, _) = secret_text(velero, "velero-velero-person", VALUES_KEY);
    assert!(person.contains("configuration"));
    assert!(!person.contains("memory"));
}

/// k3s with Traefik installed through a `HelmChart`, with `logs.general.level: DEBUG` that the
/// person set.
fn traefik_by_helm_chart() -> FakeCluster {
    let cluster = k3s(true);
    let Value::Object(layer) = json!({"logs": {"general": {"level": "DEBUG"}}}) else {
        unreachable!()
    };
    let given = Values::from([(
        "traefik".to_owned(),
        Settings {
            releases: BTreeMap::from([("traefik".to_owned(), layer)]),
            secrets: BTreeMap::new(),
        },
    )]);
    let install = plan(&cluster, Action::Install, "traefik", &given).unwrap();
    let components: Vec<&str> = install.components.iter().map(String::as_str).collect();
    write(&cluster, &install, &components);
    let configs = erase::<HelmChartConfig>();
    let mut config = cluster
        .object(&configs, Some(CHART_NAMESPACE), "traefik")
        .unwrap();
    config.metadata.managed_fields = Some(vec![ManagedFieldsEntry {
        manager: Some(SETTINGS_FIELD_MANAGER.to_owned()),
        operation: Some("Apply".to_owned()),
        fields_v1: Some(FieldsV1(json!({"f:spec": {"f:values": {"f:logs": {}}}}))),
        ..ManagedFieldsEntry::default()
    }]);
    cluster.put(&configs, config);
    cluster
}

/// Given Traefik installed through a `HelmChart` with a setting the person made, when the Jobs
/// of `crowdsec` take Traefik over, then the setting is Traefik's Person Secret, written as the
/// settings field manager, and `crowdsec`'s Job does not write it again once an earlier Job did.
#[test]
fn a_contributor_job_keeps_the_persons_layer_of_the_target_it_takes_over() {
    let cluster = traefik_by_helm_chart();
    let jobs = component_jobs(&cluster, "crowdsec", &Values::new());
    let writer = (jobs.iter())
        .find(|j| {
            (j.objects.iter())
                .any(|d| d.object.metadata.name.as_deref() == Some("traefik-traefik-person"))
        })
        .unwrap();
    let (person, manager) = secret_text(writer, "traefik-traefik-person", VALUES_KEY);
    assert!(person.contains("DEBUG"));
    assert_eq!(manager, SETTINGS_FIELD_MANAGER);

    let secrets = erase::<Secret>();
    let mut written = DynamicObject::new("traefik-traefik-person", &secrets);
    written.metadata.namespace = Some(TARGET.namespace.to_owned());
    cluster.put(&secrets, written);
    let jobs = component_jobs(&cluster, "crowdsec", &Values::new());
    let crowdsec = jobs.iter().find(|j| j.component == "crowdsec").unwrap();
    assert!(
        !crowdsec
            .objects
            .iter()
            .any(|d| d.object.metadata.name.as_deref() == Some("traefik-traefik-person")),
        "the config's older settings replaced the Person Secret an earlier Job wrote"
    );
}

/// Given Traefik installed through a `HelmChart` with a setting the person made, when the person
/// installs `crowdsec` with a new Traefik setting, then Traefik's own Job writes the new setting
/// and `crowdsec`'s Job does not write the config's older one over it.
#[test]
fn a_contributor_job_keeps_the_person_secret_an_earlier_job_of_the_plan_writes() {
    let cluster = traefik_by_helm_chart();
    let Value::Object(layer) = json!({"logs": {"general": {"level": "ERROR"}}}) else {
        unreachable!()
    };
    let given = Values::from([(
        "traefik".to_owned(),
        Settings {
            releases: BTreeMap::from([("traefik".to_owned(), layer)]),
            secrets: BTreeMap::new(),
        },
    )]);
    let jobs = component_jobs(&cluster, "crowdsec", &given);
    let traefik = jobs.iter().find(|j| j.component == "traefik").unwrap();
    let (person, _) = secret_text(traefik, "traefik-traefik-person", VALUES_KEY);
    assert!(person.contains("ERROR"));
    let crowdsec = jobs.iter().find(|j| j.component == "crowdsec").unwrap();
    assert!(
        !crowdsec
            .objects
            .iter()
            .any(|d| d.object.metadata.name.as_deref() == Some("traefik-traefik-person")),
        "the config's older settings replaced the Person Secret of Traefik's Job"
    );
}

/// Given Traefik installed through a `HelmChart` with a setting the person made, and `crowdsec`
/// that contributes to it, when `crowdsec` is removed, then the Job that upgrades Traefik without
/// the contribution keeps the setting in Traefik's Person Secret.
#[test]
fn a_removal_keeps_the_persons_layer_of_the_target_it_upgrades() {
    let cluster = traefik_by_helm_chart();
    let install = plan(&cluster, Action::Install, "crowdsec", &Values::new()).unwrap();
    let components: Vec<&str> = install.components.iter().map(String::as_str).collect();
    write(&cluster, &install, &components);
    let removal = removal_job(&cluster, "crowdsec").unwrap();
    let (person, manager) = secret_text(&removal, "traefik-traefik-person", VALUES_KEY);
    assert!(person.contains("DEBUG"));
    assert_eq!(manager, SETTINGS_FIELD_MANAGER);
}

/// Given a removal of Velero that stopped after it deleted the `HelmChart` and the Helm release,
/// when the removal is planned again, then the Job still retires the config left behind.
#[test]
fn a_removal_retires_a_config_an_earlier_removal_left() {
    let cluster = velero_by_helm_chart();
    let charts = erase::<HelmChart>();
    ready(cluster.delete(
        &charts,
        Some(CHART_NAMESPACE),
        "velero",
        &Preconditions::default(),
        false,
    ))
    .unwrap();
    let removal = removal_job(&cluster, "velero").unwrap();
    let chart = removal
        .spec
        .remove
        .iter()
        .find(|r| matches!(r, ReleaseSpec::Helm(_)))
        .unwrap();
    assert_eq!(chart.removal_steps().last(), Some(&Step::Retire));
}

/// Given Velero installed through a `HelmChart`, when its removal Job is planned, then the Job
/// takes the release over before it uninstalls it, and deletes the `HelmChart` after.
#[test]
fn a_removal_job_takes_over_a_release_a_helm_chart_installed() {
    let cluster = velero_by_helm_chart();
    let removal = removal_job(&cluster, "velero").unwrap();
    let chart = removal
        .spec
        .remove
        .iter()
        .find(|r| matches!(r, ReleaseSpec::Helm(_)))
        .unwrap();
    assert_eq!(
        chart.removal_steps(),
        [Step::Adopt, Step::Uninstall, Step::Retire]
    );
}
