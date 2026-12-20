#![expect(
    clippy::disallowed_types,
    reason = "the cases are objects as JSON, the shape the API server gives"
)]

use std::collections::BTreeMap;

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::Node;
use serde_json::json;

use super::*;
use crate::cluster::fake::{FakeCluster, ready};
use crate::facts::facts;
use crate::install::fixture::{fixed_bytes, manifests, snapshot};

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

const SUC_ID: &str = "system-upgrade-controller";
const SUC_PARENT: &str = "applyset-system-upgrade-controller-controller";
const SUC_NAMESPACE: &str = "system-upgrade";

fn config_maps() -> ApiResource {
    api_resource(&served("", "v1", "configmaps", "ConfigMap", true))
}

/// system-upgrade-controller, installed by the engine on a cluster that serves `ConfigMap`s.
fn installed_suc() -> FakeCluster {
    let cluster = k3s_serving(
        true,
        vec![served("", "v1", "configmaps", "ConfigMap", true)],
    );
    let install = plan(&cluster, Action::Install, SUC_ID, &Values::new()).unwrap();
    write(&cluster, &install, &[SUC_ID]);
    let crds = erase::<CustomResourceDefinition>();
    let mut crd = cluster
        .object(&crds, None, "plans.upgrade.cattle.io")
        .unwrap();
    crd.data["status"] = json!({"conditions": [
        {"type": "NamesAccepted", "status": "True"},
        {"type": "Established", "status": "True"},
    ]});
    cluster.put(&crds, crd);
    cluster
}

/// Puts a `ConfigMap` labelled as a member of the controller release's set, written for
/// `component`.
fn put_member(cluster: &FakeCluster, name: &str, component: &str) -> DynamicObject {
    let id = applyset::id(SUC_PARENT, SUC_NAMESPACE);
    cluster.put(
        &config_maps(),
        object(json!({
            "apiVersion": "v1", "kind": "ConfigMap",
            "metadata": {"name": name, "namespace": SUC_NAMESPACE, "labels": {
                applyset::PART_OF: id, COMPONENT: component, MANAGED_BY: MANAGED_BY_ZEABUR,
            }},
        })),
    )
}

/// Makes the parent on the cluster list `ConfigMap`s, as a catalog release with a `ConfigMap` in
/// the controller release left it.
fn list_config_maps(cluster: &FakeCluster) {
    let secrets = erase::<Secret>();
    let mut parent = cluster
        .object(&secrets, Some(SUC_NAMESPACE), SUC_PARENT)
        .unwrap();
    parent.metadata.annotations.get_or_insert_default().insert(
        applyset::GROUP_KINDS.to_owned(),
        "ConfigMap,Deployment.apps".to_owned(),
    );
    cluster.put(&secrets, parent);
}

fn controller_step(plan: &Plan) -> &StepPlan {
    plan.steps
        .iter()
        .find(|s| s.component == SUC_ID && s.release == "controller")
        .unwrap()
}

fn parent_kinds(step: &StepPlan) -> String {
    let parent = step
        .writes
        .iter()
        .find(|w| w.object.metadata.name.as_deref() == Some(SUC_PARENT))
        .unwrap();
    parent.object.metadata.annotations.as_ref().unwrap()[applyset::GROUP_KINDS].clone()
}

/// Given a `ConfigMap` of the controller release that the catalog no longer has, and one with the
/// same set label that the engine wrote for another component, when the install is planned
/// again, then the release's step deletes the first with its `uid`, after its writes, and the
/// parent keeps listing `ConfigMap`s. Once it is gone, the parent lists only the release's kinds.
#[test]
fn an_upgrade_deletes_the_members_the_release_no_longer_has() {
    let cluster = installed_suc();
    let old = put_member(&cluster, "old", SUC_ID);
    put_member(&cluster, "other", "traefik");
    list_config_maps(&cluster);

    let upgrade = plan(&cluster, Action::Install, SUC_ID, &Values::new()).unwrap();
    let step = controller_step(&upgrade);
    assert_eq!(step.progress, Progress::Pending);
    let deletes: Vec<&Write> = (step.writes.iter())
        .filter(|w| matches!(w.op, Op::Delete(_)))
        .collect();
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0].object.metadata.name.as_deref(), Some("old"));
    assert_eq!(
        deletes[0].op,
        Op::Delete(Some(Preconditions {
            uid: old.metadata.uid,
            resource_version: None,
        }))
    );
    assert!(matches!(step.writes.last().unwrap().op, Op::Delete(_)));
    assert_eq!(parent_kinds(step), "ConfigMap,Deployment.apps");

    for _ in 0..2 {
        let next = plan(&cluster, Action::Install, SUC_ID, &Values::new()).unwrap();
        ready(crate::apply::apply_next(&cluster, &next)).unwrap();
    }
    let configs = config_maps();
    assert!(
        cluster
            .object(&configs, Some(SUC_NAMESPACE), "old")
            .is_none()
    );
    assert!(
        cluster
            .object(&configs, Some(SUC_NAMESPACE), "other")
            .is_some()
    );
    let done = plan(&cluster, Action::Install, SUC_ID, &Values::new()).unwrap();
    let step = controller_step(&done);
    assert_ne!(step.progress, Progress::Pending);
    assert_eq!(parent_kinds(step), "Deployment.apps");
}

/// The kinds and names `step` deletes, each with preconditions.
fn deleted(step: &StepPlan) -> Vec<(&str, &str)> {
    (step.writes.iter())
        .map(|w| {
            assert!(matches!(w.op, Op::Delete(Some(_))));
            (kind(&w.object), w.object.metadata.name.as_deref().unwrap())
        })
        .collect()
}

/// Given a `ConfigMap` of the controller release that the catalog no longer has, when the removal
/// is planned, then the release's step deletes it with the release's objects and keeps the
/// parent, which lists `ConfigMap`s. Once the `ConfigMap` is gone, the next plan deletes the
/// parent.
#[test]
fn a_removal_deletes_the_parent_once_the_other_members_are_gone() {
    let cluster = installed_suc();
    let old = put_member(&cluster, "old", SUC_ID);
    list_config_maps(&cluster);

    let removal = plan(&cluster, Action::Remove, SUC_ID, &Values::new()).unwrap();
    assert_eq!(
        deleted(controller_step(&removal)),
        [
            ("ConfigMap", "old"),
            ("Deployment", "system-upgrade-controller"),
        ]
    );

    let preconditions = Preconditions {
        uid: old.metadata.uid,
        resource_version: None,
    };
    ready(cluster.delete(
        &config_maps(),
        Some(SUC_NAMESPACE),
        "old",
        &preconditions,
        false,
    ))
    .unwrap();
    let removal = plan(&cluster, Action::Remove, SUC_ID, &Values::new()).unwrap();
    assert_eq!(
        deleted(controller_step(&removal)),
        [
            ("Deployment", "system-upgrade-controller"),
            ("Secret", SUC_PARENT),
        ]
    );
}

/// Given a release whose objects are all gone from the catalog but whose parent lists a
/// `ConfigMap` it wrote, when the install is planned, then its step keeps the parent and deletes
/// the `ConfigMap`.
#[test]
fn a_release_without_members_still_deletes_the_old_ones() {
    let cluster = installed_suc();
    let id = applyset::id("applyset-system-upgrade-controller-crds", SUC_NAMESPACE);
    let old = cluster.put(
        &config_maps(),
        object(json!({
            "apiVersion": "v1", "kind": "ConfigMap",
            "metadata": {"name": "old", "namespace": SUC_NAMESPACE, "labels": {
                applyset::PART_OF: id, COMPONENT: SUC_ID, MANAGED_BY: MANAGED_BY_ZEABUR,
            }},
        })),
    );
    let secrets = erase::<Secret>();
    let name = "applyset-system-upgrade-controller-crds";
    let mut parent = cluster.object(&secrets, Some(SUC_NAMESPACE), name).unwrap();
    parent
        .metadata
        .annotations
        .get_or_insert_default()
        .insert(applyset::GROUP_KINDS.to_owned(), "ConfigMap".to_owned());
    cluster.put(&secrets, parent);

    let upgrade = plan(&cluster, Action::Install, SUC_ID, &Values::new()).unwrap();
    let step = (upgrade.steps.iter())
        .find(|s| s.release == "crds")
        .unwrap();
    let delete = step.writes.last().unwrap();
    assert_eq!(delete.object.metadata.name.as_deref(), Some("old"));
    assert_eq!(delete.object.metadata.uid, old.metadata.uid);
    assert!(matches!(delete.op, Op::Delete(Some(_))));
}

/// Given objects an earlier engine wrote, without a parent or the set label, when the install is
/// planned, then the release's step writes them again with the label, writes the parent, and
/// deletes nothing.
#[test]
fn an_install_from_an_earlier_engine_adds_the_set_and_deletes_nothing() {
    let cluster = installed_suc();
    let secrets = erase::<Secret>();
    let parent = cluster
        .object(&secrets, Some(SUC_NAMESPACE), SUC_PARENT)
        .unwrap();
    let preconditions = Preconditions {
        uid: parent.metadata.uid,
        resource_version: None,
    };
    ready(cluster.delete(
        &secrets,
        Some(SUC_NAMESPACE),
        SUC_PARENT,
        &preconditions,
        false,
    ))
    .unwrap();
    let deployments = erase::<Deployment>();
    let mut controller = cluster
        .object(
            &deployments,
            Some(SUC_NAMESPACE),
            "system-upgrade-controller",
        )
        .unwrap();
    controller
        .metadata
        .labels
        .get_or_insert_default()
        .remove(applyset::PART_OF);
    cluster.put(&deployments, controller);

    let upgrade = plan(&cluster, Action::Install, SUC_ID, &Values::new()).unwrap();
    let step = controller_step(&upgrade);
    assert_eq!(step.progress, Progress::Pending);
    assert!(
        step.writes
            .iter()
            .all(|w| w.op == Op::Apply { force: false })
    );
    let id = applyset::id(SUC_PARENT, SUC_NAMESPACE);
    let deployment = step.writes.last().unwrap();
    assert_eq!(
        deployment.object.metadata.labels.as_ref().unwrap()[applyset::PART_OF],
        id
    );
}
