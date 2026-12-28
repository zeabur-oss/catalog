#![expect(
    clippy::disallowed_types,
    reason = "the cases are objects as JSON, the shape the API server gives"
)]

use std::collections::BTreeMap;

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::Node;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ManagedFieldsEntry, OwnerReference};
use serde_json::json;
use zeabur_catalog_format::common::PodSecurity;
use zeabur_catalog_format::component::InlineRelease;

use super::*;
use crate::apply::apply_next;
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

/// [`k3s`], whose `HelmChartConfig` CRD accepts the failure `policies`.
fn k3s_accepting(policies: &[&str]) -> FakeCluster {
    let cluster = k3s(true);
    let crds = erase::<CustomResourceDefinition>();
    let mut crd = (cluster.object(&crds, None, "helmchartconfigs.helm.cattle.io")).unwrap();
    crd.data["spec"]["versions"][0]["schema"]["openAPIV3Schema"]["properties"]["spec"]["properties"]
        ["failurePolicy"] = json!({"type": "string", "enum": policies});
    cluster.put(&crds, crd);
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
    plan_in(
        &snapshot(),
        &manifests(),
        cluster,
        action,
        component,
        given,
        take_over,
    )
}

/// [`plan_taking_over`] on `snapshot`, with the files `manifests`.
fn plan_in(
    snapshot: &Snapshot,
    manifests: &Manifests,
    cluster: &FakeCluster,
    action: Action,
    component: &str,
    given: &Values,
    take_over: &[Place],
) -> Result<Plan, PlanError> {
    let facts = ready(facts(cluster)).map_err(read_error("the facts"))?;
    let (labels, extra) = (BTreeMap::new(), BTreeMap::new());
    let world = World::new(
        snapshot,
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
        manifests,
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

fn release_progress(plan: &Plan, component: &str, release: &str) -> Progress {
    (plan.steps.iter())
        .find(|s| s.component == component && s.release == release)
        .map(|s| s.progress.clone())
        .unwrap()
}

/// [`k3s`], which serves the kinds of VictoriaLogs' `logs` release.
fn k3s_with_victoria_logs() -> FakeCluster {
    let operator = "operator.victoriametrics.com";
    k3s_serving(
        true,
        vec![
            served(operator, "v1", "vlsingles", "VLSingle", true),
            served(operator, "v1", "vlagents", "VLAgent", true),
            served(
                "networking.k8s.io",
                "v1",
                "networkpolicies",
                "NetworkPolicy",
                true,
            ),
        ],
    )
}

/// A release for newer versions of Kubernetes is left out on an older one, whose API server does
/// not serve its kinds, and the component installs without it.
#[test]
fn a_release_outside_its_kubernetes_versions_is_left_out() {
    let releases = |range: &str| {
        let mut snapshot = snapshot();
        let id = "system-upgrade-controller";
        let file = snapshot.components.get_mut(id).unwrap();
        file.declaration
            .releases
            .push(Release::Inline(InlineRelease {
                name: "policy".to_owned(),
                namespace: "system-upgrade".to_owned(),
                kube_version: Some(range.to_owned()),
                manifests: "apiVersion: admissionregistration.k8s.io/v1\n\
                        kind: MutatingAdmissionPolicy\nmetadata: {name: waits}\n"
                    .to_owned(),
            }));
        let values = Values::new();
        plan_in(
            &snapshot,
            &manifests(),
            &k3s(true),
            Action::Install,
            id,
            &values,
            &[],
        )
        .unwrap()
        .steps
        .into_iter()
        .any(|s| s.release == "policy")
    };
    assert!(releases(">=1.36.0-0"));
    assert!(!releases(">=1.37.0-0"));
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
    let waiting = |name: &str| {
        Progress::Waiting(Awaited {
            kind: "Deployment".to_owned(),
            namespace: Some("keda".to_owned()),
            name: Some(name.to_owned()),
            reason: None,
        })
    };
    let checks: Vec<(&str, &str, &Progress)> = (held.checks.iter())
        .map(|c| (c.component.as_str(), c.name.as_str(), &c.progress))
        .collect();
    assert_eq!(
        checks,
        [
            ("keda", "operator", &waiting("keda-operator")),
            ("keda", "webhook", &waiting("keda-admission-webhooks")),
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

#[test]
fn a_vtsingle_in_another_namespace_prevents_operator_removal() {
    let traces = served(
        "operator.victoriametrics.com",
        "v1",
        "vtsingles",
        "VTSingle",
        true,
    );
    let cluster = k3s_serving(true, vec![traces.clone()]);
    let id = "victoria-metrics-operator";
    let install = plan(&cluster, Action::Install, id, &Values::new()).unwrap();
    write(&cluster, &install, &[id]);
    cluster.put(
        &api_resource(&traces),
        object(json!({
            "apiVersion": "operator.victoriametrics.com/v1", "kind": "VTSingle",
            "metadata": {"namespace": "another", "name": "traces"}
        })),
    );
    assert_eq!(
        plan(&cluster, Action::Remove, id, &Values::new()),
        Err(PlanError::InUse {
            component: id.to_owned(),
            users: vec!["VTSingle another/traces".to_owned()],
        })
    );
}

/// Given `victoria-logs` and the Deployment that the operator made from its `VLSingle`, when
/// `victoria-logs` is removed, then the removal is done only when the Deployment is gone too, so
/// the removal of the operator that follows is not refused.
#[test]
fn a_removal_waits_for_the_workloads_an_operator_made() {
    let vlsingles = served(
        "operator.victoriametrics.com",
        "v1",
        "vlsingles",
        "VLSingle",
        true,
    );
    let cluster = k3s_serving(true, vec![vlsingles.clone()]);
    let install = plan(&cluster, Action::Install, "victoria-logs", &Values::new()).unwrap();
    let components: Vec<&str> = install.components.iter().map(String::as_str).collect();
    write(&cluster, &install, &components);
    let vlsingle = cluster
        .object(
            &api_resource(&vlsingles),
            Some("observability"),
            "victoria-logs",
        )
        .unwrap();
    let mut made = deployment("observability", "vlsingle-victoria-logs");
    made.metadata.labels = Some(BTreeMap::from([(
        "app.kubernetes.io/name".to_owned(),
        "vlsingle".to_owned(),
    )]));
    made.metadata.owner_references = Some(vec![OwnerReference {
        api_version: "operator.victoriametrics.com/v1".to_owned(),
        kind: "VLSingle".to_owned(),
        name: "victoria-logs".to_owned(),
        uid: vlsingle.metadata.uid.unwrap(),
        controller: Some(true),
        block_owner_deletion: Some(true),
    }]);
    cluster.put(&erase::<Deployment>(), made);

    let remove = |id| plan(&cluster, Action::Remove, id, &Values::new());
    ready(apply_next(&cluster, &remove("victoria-logs").unwrap())).unwrap();
    assert!(!remove("victoria-logs").unwrap().done);

    cluster.collect_garbage();
    assert!(remove("victoria-logs").unwrap().done);
    assert!(remove("victoria-metrics-operator").is_ok());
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

/// Removing a manifest release must keep its CRDs and all their custom resources.
#[test]
fn a_removal_keeps_a_crd_the_engine_applied() {
    let cluster = k3s(true);
    let id = "system-upgrade-controller";
    let install = plan(&cluster, Action::Install, id, &Values::new()).unwrap();
    write(&cluster, &install, &[id]);

    let removal = plan(&cluster, Action::Remove, id, &Values::new()).unwrap();
    assert!(
        removal
            .leftovers
            .iter()
            .any(|l| l == "customresourcedefinitions/plans.upgrade.cattle.io")
    );
    assert!(
        removal
            .steps
            .iter()
            .flat_map(|s| &s.writes)
            .all(|w| kind(&w.object) != CustomResourceDefinition::KIND)
    );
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
    let Value::Object(layer) = json!({"configuration": {"backupSyncPeriod": "5m"}}) else {
        unreachable!()
    };
    Values::from([(
        "velero".to_owned(),
        Settings {
            releases: BTreeMap::from([("velero".to_owned(), layer)]),
            secrets: BTreeMap::new(),
        },
    )])
}

#[test]
fn a_second_install_keeps_both_oauth_keys_from_the_cluster() {
    let cluster = k3s(true);
    let id = "tailscale-operator";
    let settings = Settings {
        secrets: BTreeMap::from([
            ("tailscale/operator-oauth/client_id".into(), "id".into()),
            (
                "tailscale/operator-oauth/client_secret".into(),
                "token".into(),
            ),
        ]),
        ..Settings::default()
    };
    let given = Values::from([(id.to_owned(), settings)]);
    let first = plan(&cluster, Action::Install, id, &given).unwrap();
    write(&cluster, &first, &[id]);
    let again = plan(&cluster, Action::Install, id, &Values::new()).unwrap();
    assert_eq!(again.missing, None);
    for (key, expected) in [("client_id", "id"), ("client_secret", "token")] {
        let kept = again.secrets.iter().find(|s| s.secret.key == key).unwrap();
        assert_eq!(kept.state, crate::inputs::InputState::Kept);
        assert_eq!(kept.value.as_deref(), Some(expected));
    }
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

/// Given a component with settings whose `HelmChartConfig` has the policy that the CRD fills in,
/// when it is planned again without a change of the settings, then both objects get a policy that
/// keeps a failed release and that the CRD accepts, the settings stay, and once written nothing is
/// left to write.
#[test]
fn an_installed_component_gets_the_policy_that_keeps_a_failed_release() {
    for (accepted, policy) in [
        (&["abort", "reinstall", "retry"][..], "retry"),
        (&["abort", "reinstall"], "abort"),
    ] {
        let cluster = k3s_accepting(accepted);
        let first = plan(&cluster, Action::Install, "velero", &velero_given()).unwrap();
        write(&cluster, &first, &["velero"]);
        let configs = erase::<HelmChartConfig>();
        let mut config = (cluster.object(&configs, Some(CHART_NAMESPACE), "velero")).unwrap();
        let values = config.data["spec"]["values"].clone();
        config.data["spec"]["failurePolicy"] = json!("reinstall");
        cluster.put(&configs, config);

        let again = plan(&cluster, Action::Install, "velero", &Values::new()).unwrap();
        assert_eq!(
            release_progress(&again, "velero", "velero"),
            Progress::Pending
        );
        write(&cluster, &again, &["velero"]);
        let spec = |resource| {
            let object = cluster.object(&resource, Some(CHART_NAMESPACE), "velero");
            object.unwrap().data["spec"].clone()
        };
        assert_eq!(spec(configs)["failurePolicy"], policy);
        assert_eq!(spec(erase::<HelmChart>())["failurePolicy"], policy);
        assert_eq!(spec(erase::<HelmChartConfig>())["values"], values);

        let settled = plan(&cluster, Action::Install, "velero", &Values::new()).unwrap();
        assert_eq!(
            release_progress(&settled, "velero", "velero"),
            Progress::Ready
        );
    }
}

/// Given a `HelmChart` with another failure policy than its `HelmChartConfig`, which decides, when
/// the component is planned again, then nothing is left to write: helm-controller would start no
/// Job for it. A new chart version is still written.
#[test]
fn a_policy_that_the_config_overrides_is_not_written() {
    let cluster = k3s_accepting(&["abort", "reinstall", "retry"]);
    let first = plan(&cluster, Action::Install, "velero", &velero_given()).unwrap();
    write(&cluster, &first, &["velero"]);
    let charts = erase::<HelmChart>();
    let progress_with = |field: &str, value: &str| {
        let mut chart = (cluster.object(&charts, Some(CHART_NAMESPACE), "velero")).unwrap();
        chart.data["spec"][field] = json!(value);
        cluster.put(&charts, chart);
        let again = plan(&cluster, Action::Install, "velero", &Values::new()).unwrap();
        release_progress(&again, "velero", "velero")
    };
    assert_eq!(progress_with("failurePolicy", "reinstall"), Progress::Ready);
    assert_eq!(progress_with("version", "0.0.1"), Progress::Pending);
}

/// Given a complete Helm Job, when the newest record of the release is `failed`, then the step is
/// a failure, and once a later record is `deployed` it is ready.
#[test]
fn a_complete_job_of_a_failed_release_is_not_ready() {
    let cluster = k3s_accepting(&["abort", "reinstall", "retry"]);
    let first = plan(&cluster, Action::Install, "velero", &velero_given()).unwrap();
    write(&cluster, &first, &["velero"]);
    let record = |version: u32, status: &str| {
        cluster.put(
            &erase::<Secret>(),
            object(json!({"apiVersion": "v1", "kind": "Secret",
                "metadata": {"name": format!("sh.helm.release.v1.velero.v{version}"),
                             "namespace": "velero",
                             "labels": {"owner": "helm", "name": "velero", "status": status,
                                        "version": version.to_string()}}})),
        );
        let now = plan(&cluster, Action::Install, "velero", &Values::new()).unwrap();
        release_progress(&now, "velero", "velero")
    };
    assert_eq!(record(9, "deployed"), Progress::Ready);
    assert!(matches!(record(10, "failed"), Progress::Failed(_)));
    assert_eq!(record(11, "deployed"), Progress::Ready);
}

/// Given a chart without a `targetNamespace`, when another namespace holds a failed release of the
/// same name, then the chart is ready: its release is in its own namespace.
#[test]
fn a_failed_release_of_the_same_name_elsewhere_is_not_the_charts() {
    let cluster = k3s(true);
    let chart: HelmChart = serde_json::from_value(json!({
        "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
        "metadata": {"name": "app", "namespace": CHART_NAMESPACE}, "spec": {}
    }))
    .unwrap();
    let progress = |namespace: &str| {
        cluster.put(
            &erase::<Secret>(),
            object(json!({"apiVersion": "v1", "kind": "Secret",
                "metadata": {"name": "sh.helm.release.v1.app.v1", "namespace": namespace,
                             "labels": {"owner": "helm", "name": "app", "status": "failed",
                                        "version": "1"}}})),
        );
        ready(helm_progress(&cluster, &chart, Progress::Ready)).unwrap()
    };
    assert_eq!(progress("shop"), Progress::Ready);
    assert!(matches!(progress(CHART_NAMESPACE), Progress::Failed(_)));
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

/// An inline release uses the component's typed form.
#[test]
fn an_inline_release_has_its_inputs() {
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
    let field = logs
        .inputs
        .iter()
        .find(|i| i.name == "storageClass")
        .unwrap();
    assert_eq!(
        field.schema.kind,
        zeabur_catalog_format::input::ValueType::String
    );
    assert_ne!(field.description, "");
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

/// Given VictoriaLogs written with a storage class, when its install is planned with another one
/// from the same catalog file, then its step is pending until the new one is written.
#[test]
fn a_changed_input_of_an_inline_release_is_written() {
    let cluster = k3s_with_victoria_logs();
    let given = |class: &str| {
        let release = Map::from_iter([("storageClass".to_owned(), json!(class))]);
        let mut values = Values::new();
        (values
            .entry("victoria-logs".to_owned())
            .or_default()
            .releases)
            .insert("logs".to_owned(), release);
        values
    };
    let planned =
        |class: &str| plan(&cluster, Action::Install, "victoria-logs", &given(class)).unwrap();
    let logs = |plan: &Plan| release_progress(plan, "victoria-logs", "logs");
    write(&cluster, &planned("fast"), &["victoria-logs"]);
    assert_ne!(logs(&planned("fast")), Progress::Pending);

    let changed = planned("slow");
    assert_eq!(logs(&changed), Progress::Pending);
    write(&cluster, &changed, &["victoria-logs"]);
    assert_ne!(logs(&planned("slow")), Progress::Pending);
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

/// Given KEDA removed with `helm uninstall --keep-history`, when the add-on that needs it is
/// planned, then KEDA does not count as running and the plan is refused: Helm does not install
/// under a name whose history it keeps.
#[test]
fn an_uninstalled_release_does_not_run_and_keeps_its_name() {
    let cluster = k3s(true);
    let record = |version: u32, status: &str| {
        cluster.put(
            &erase::<Secret>(),
            object(json!({
                "apiVersion": "v1", "kind": "Secret",
                "metadata": {"name": format!("sh.helm.release.v1.keda.v{version}"),
                             "namespace": "keda",
                             "labels": {"owner": "helm", "name": "keda", "status": status,
                                        "version": version.to_string()}},
            })),
        );
    };
    let add_on = || {
        plan(
            &cluster,
            Action::Install,
            "keda-http-add-on",
            &Values::new(),
        )
    };
    record(1, "superseded");
    record(2, "deployed");
    assert_eq!(add_on().unwrap().components, ["keda-http-add-on"]);

    record(2, "uninstalled");
    assert_eq!(
        add_on(),
        Err(PlanError::ReleaseHistory {
            component: "keda".to_owned(),
            release: "keda".to_owned(),
            namespace: "keda".to_owned(),
        })
    );
}

/// Given a K3s that runs without its Traefik and the Traefik CRDs, which an install writes before
/// the chart, when the install is planned again, then it goes on: CRDs alone are not K3s's Traefik.
#[test]
fn the_crds_of_traefik_do_not_count_as_the_traefik_of_k3s() {
    let cluster = k3s(true);
    let mut crd = crd_storing("ingressroutes.traefik.io", &["v1alpha1"], &["v1alpha1"]);
    crd.metadata.labels = Some(BTreeMap::from([
        (COMPONENT.to_owned(), "traefik".to_owned()),
        (MANAGED_BY.to_owned(), MANAGED_BY_ZEABUR.to_owned()),
    ]));
    cluster.put(&erase::<CustomResourceDefinition>(), crd);

    let install = plan(&cluster, Action::Install, "traefik", &Values::new()).unwrap();
    assert!(install.steps.iter().any(|s| s.release == "traefik"));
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

/// Given a shared namespace that is `privileged` in every mode and whose Pods break `restricted`,
/// when a component that declares `restricted` is written, then the namespace keeps every mode, so
/// the component that needs `privileged` is not written again.
#[test]
fn a_namespace_that_keeps_its_level_keeps_it_in_every_mode() {
    let labels = POD_SECURITY_MODES.map(|mode| (mode.to_owned(), "privileged".to_owned()));
    let write =
        cert_manager_namespace(&json!(BTreeMap::from(labels.clone())), &[BREAKS_RESTRICTED]);
    let written = write.object.metadata.labels.unwrap();
    for (mode, level) in labels {
        assert_eq!(written.get(&mode), Some(&level), "{mode}");
    }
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

/// The progress of cert-manager's chart release, whose other objects are written, on a cluster
/// whose `cert-manager` namespace has `labels` and warns with `warnings`.
fn written_with_namespace(labels: &Value, warnings: &[&str]) -> Progress {
    let cluster = k3s(true);
    let first = plan(&cluster, Action::Install, "cert-manager", &Values::new()).unwrap();
    write(&cluster, &first, &["cert-manager"]);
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
    let again = plan(&cluster, Action::Install, "cert-manager", &Values::new()).unwrap();
    release_progress(&again, "cert-manager", "cert-manager")
}

/// Given cert-manager written and its namespace changed since, when its install is planned
/// again, then a missing level makes the step pending. A level that allows more, which another
/// component of the namespace can need, and one the plan keeps for the namespace's Pods do not.
#[test]
fn a_namespace_that_lacks_a_label_is_written() {
    let level = |enforce: &str, others: &str| json!({Level::ENFORCE: enforce, Level::AUDIT: others, Level::WARN: others});
    for (labels, warnings, pending) in [
        (level("restricted", "restricted"), &[][..], false),
        (json!({}), &[], true),
        (json!({Level::ENFORCE: "restricted"}), &[], true),
        (level("unknown", "restricted"), &[], true),
        (level("privileged", "baseline"), &[], false),
        (
            level("privileged", "restricted"),
            &[BREAKS_RESTRICTED],
            false,
        ),
        (
            json!({Level::AUDIT: "restricted", Level::WARN: "restricted"}),
            &[BREAKS_RESTRICTED],
            false,
        ),
    ] {
        let progress = written_with_namespace(&labels, warnings);
        assert_eq!(progress == Progress::Pending, pending, "{labels}");
    }
}

/// Given VictoriaLogs and its operator, which share a namespace and declare `privileged` and
/// `restricted`, when both are written, then neither needs a write again: a shared namespace
/// does not go back and forth.
#[test]
fn components_of_one_namespace_agree_on_its_level() {
    let cluster = k3s_with_victoria_logs();
    let install = || plan(&cluster, Action::Install, "victoria-logs", &Values::new()).unwrap();
    let first = install();
    let components: Vec<&str> = first.components.iter().map(String::as_str).collect();
    write(&cluster, &first, &components);
    let pending = |plan: &Plan| {
        [
            ("victoria-metrics-operator", "operator"),
            ("victoria-logs", "logs"),
        ]
        .map(|(component, release)| release_progress(plan, component, release) == Progress::Pending)
    };
    assert_eq!(pending(&install()), [false, false]);

    // `restricted` refuses the Pods of VictoriaLogs, so only its step is written again.
    let mut namespace = (cluster.object(&erase::<Namespace>(), None, "observability")).unwrap();
    for mode in [Level::ENFORCE, Level::AUDIT, Level::WARN] {
        (namespace.metadata.labels.get_or_insert_default())
            .insert(mode.to_owned(), "restricted".to_owned());
    }
    cluster.put(&erase::<Namespace>(), namespace);
    assert_eq!(pending(&install()), [false, true]);
}

/// Given two components of one namespace where the one that is written first needs the level that
/// allows more, when both are written, then the first one is written again and the plan ends there.
#[test]
fn the_level_that_allows_more_wins_in_a_shared_namespace() {
    let mut snapshot = snapshot();
    for (id, level) in [
        ("victoria-metrics-operator", PodSecurity::Privileged),
        ("victoria-logs", PodSecurity::Restricted),
    ] {
        let file = snapshot.components.get_mut(id).unwrap();
        file.declaration.security.pod_security = level;
    }
    let cluster = k3s_with_victoria_logs();
    let install = || {
        let id = "victoria-logs";
        let values = Values::new();
        plan_in(
            &snapshot,
            &manifests(),
            &cluster,
            Action::Install,
            id,
            &values,
            &[],
        )
        .unwrap()
    };
    let operator = |plan: &Plan| release_progress(plan, "victoria-metrics-operator", "operator");
    let first = install();
    let components: Vec<&str> = first.components.iter().map(String::as_str).collect();
    write(&cluster, &first, &components);

    let again = install();
    assert_eq!(operator(&again), Progress::Pending);
    write(&cluster, &again, &["victoria-metrics-operator"]);
    let last = install();
    assert_ne!(operator(&last), Progress::Pending);
    assert_ne!(
        release_progress(&last, "victoria-logs", "logs"),
        Progress::Pending
    );
}

#[test]
fn falco_installs_only_the_missing_report_crd() {
    let mut catalog = snapshot();
    let file = catalog.components.get_mut("falco").unwrap();
    file.declaration =
        serde_saphyr::from_str(include_str!("../../../../components/falco/component.yaml"))
            .unwrap();
    let crd = |name: &str| {
        json!({
            "apiVersion": "apiextensions.k8s.io/v1", "kind": "CustomResourceDefinition",
            "metadata": {"name": name},
        })
    };
    let mut files = Manifests::new();
    let plural = ["policyreports", "clusterpolicyreports"];
    for download in downloads(file).unwrap() {
        let kind = plural
            .iter()
            .find(|kind| download.url.ends_with(&format!("_{kind}.yaml")))
            .unwrap();
        files.insert(
            download.url,
            crd(&format!("{kind}.wgpolicyk8s.io")).to_string().into(),
        );
    }
    let [report, cluster_report] = plural.map(|kind| format!("{kind}.wgpolicyk8s.io"));
    for (present, missing) in [(&report, &cluster_report), (&cluster_report, &report)] {
        let cluster = k3s(true);
        cluster.put(&erase::<CustomResourceDefinition>(), object(crd(present)));
        let plan = plan_in(
            &catalog,
            &files,
            &cluster,
            Action::Install,
            "falco",
            &Values::new(),
            &[],
        )
        .unwrap();
        let writes = |name| {
            plan.steps
                .iter()
                .flat_map(|step| &step.writes)
                .any(|write| write.object.metadata.name.as_ref() == Some(name))
        };
        assert!(writes(missing), "missing {missing}");
        assert!(!writes(present), "must keep {present}");
    }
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

/// A CRD `name` with the versions `spec` and the stored versions `stored`.
fn crd_storing(name: &str, spec: &[&str], stored: &[&str]) -> DynamicObject {
    let versions: Vec<Value> = spec
        .iter()
        .map(|v| json!({"name": v, "served": true, "storage": true}))
        .collect();
    object(json!({
        "apiVersion": "apiextensions.k8s.io/v1", "kind": "CustomResourceDefinition",
        "metadata": {"name": name},
        "spec": {"group": "example.com", "scope": "Cluster",
                 "names": {"kind": "Example", "plural": "examples"}, "versions": versions},
        "status": {"storedVersions": stored},
    }))
}

/// Given a live CRD that stores `v1beta1` and a new CRD without that version, when the write is
/// checked, then it is refused with the dropped version. A new CRD that keeps every stored
/// version passes, and so does one that adds a version.
#[test]
fn a_crd_that_drops_a_stored_version_is_refused() {
    let live = crd_storing(
        "examples.example.com",
        &["v1beta1", "v1"],
        &["v1beta1", "v1"],
    );
    assert_eq!(
        refuse_dropped_stored_versions(
            "suc",
            &crd_storing("examples.example.com", &["v1"], &[]),
            Some(&live)
        ),
        Err(PlanError::StoredVersionDropped {
            component: "suc".to_owned(),
            crd: "examples.example.com".to_owned(),
            versions: vec!["v1beta1".to_owned()],
        })
    );
    for kept in [&["v1beta1", "v1"][..], &["v1beta1", "v1", "v2"]] {
        assert_eq!(
            refuse_dropped_stored_versions(
                "suc",
                &crd_storing("examples.example.com", kept, &[]),
                Some(&live)
            ),
            Ok(())
        );
    }
}

/// Given a live CRD of a component's CRD release that stores a version the release lacks, when
/// the install is planned, then it is refused. When the stored version is one the release has,
/// the plan writes the CRD.
#[test]
fn an_install_over_a_crd_with_a_dropped_stored_version_is_refused() {
    let put = |stored: &[&str]| {
        let cluster = k3s(true);
        let mut live = crd_storing("plans.upgrade.cattle.io", &["v1", "v0"], stored);
        live.metadata.labels = Some(BTreeMap::from([
            (COMPONENT.to_owned(), "system-upgrade-controller".to_owned()),
            (MANAGED_BY.to_owned(), MANAGED_BY_ZEABUR.to_owned()),
        ]));
        cluster.put(&erase::<CustomResourceDefinition>(), live);
        plan(
            &cluster,
            Action::Install,
            "system-upgrade-controller",
            &Values::new(),
        )
    };
    assert_eq!(
        put(&["v0", "v1alpha1"]),
        Err(PlanError::StoredVersionDropped {
            component: "system-upgrade-controller".to_owned(),
            crd: "plans.upgrade.cattle.io".to_owned(),
            versions: vec!["v0".to_owned(), "v1alpha1".to_owned()],
        })
    );
    assert!(put(&["v1"]).is_ok());
}

/// Plans the install of a component over a CRD that `manager` created, taking it over if `take`.
fn plan_over_crd(manager: &str, operation: &str, take: bool) -> Result<Plan, PlanError> {
    let cluster = k3s(true);
    let mut live = crd_storing("plans.upgrade.cattle.io", &["v1"], &["v1"]);
    live.metadata.managed_fields = Some(vec![ManagedFieldsEntry {
        manager: Some(manager.to_owned()),
        operation: Some(operation.to_owned()),
        ..ManagedFieldsEntry::default()
    }]);
    cluster.put(&erase::<CustomResourceDefinition>(), live);
    let component = "system-upgrade-controller";
    let places = if take {
        let first = plan(&cluster, Action::Install, component, &Values::new())?;
        (first.steps.iter())
            .flat_map(|s| &s.writes)
            .filter(|w| w.object.metadata.name.as_deref() == Some("plans.upgrade.cattle.io"))
            .filter_map(|w| w.place.clone())
            .collect()
    } else {
        Vec::new()
    };
    plan_taking_over(
        &cluster,
        Action::Install,
        component,
        &Values::new(),
        &places,
    )
}

fn crd_op(plan: &Plan) -> Op {
    (plan.steps.iter())
        .flat_map(|s| &s.writes)
        .find(|w| w.object.metadata.name.as_deref() == Some("plans.upgrade.cattle.io"))
        .unwrap()
        .op
        .clone()
}

/// Plans the install of Velero, whose CRD release `velero-crds` writes `backups.velero.io`, over
/// that CRD as Helm made it, with the `HelmChart` of the chart as `chart` says: `None` for none,
/// `Some(true)` for one the engine wrote, `Some(false)` for another's. `others` are the other
/// managers of the CRD, each with the subresource it wrote.
fn plan_velero_crds(
    chart: Option<bool>,
    others: &[(&str, Option<&str>)],
) -> Result<Plan, PlanError> {
    let mut snapshot = snapshot();
    let Release::Manifest(mut crds) =
        snapshot.components["traefik"].declaration.releases[0].clone()
    else {
        panic!("expected a manifest release");
    };
    "velero-crds".clone_into(&mut crds.name);
    crds.urls = vec!["https://crds.invalid/velero.yaml".to_owned()];
    crds.skip_if_present.clear();
    let velero = &mut snapshot.components.get_mut("velero").unwrap().declaration;
    velero.releases.insert(0, Release::Manifest(crds));
    let text = "apiVersion: apiextensions.k8s.io/v1\nkind: CustomResourceDefinition\nmetadata:\n  \
                name: backups.velero.io\nspec:\n  group: velero.io\n  scope: Namespaced\n  \
                names: {kind: Backup, plural: backups}\n  \
                versions: [{name: v1, served: true, storage: true}]\n";
    let mut files = manifests();
    files.insert("https://crds.invalid/velero.yaml".to_owned(), text.into());
    let cluster = k3s(true);
    let mut live = crd_storing("backups.velero.io", &["v1"], &["v1"]);
    live.metadata.managed_fields = Some(
        std::iter::once(&("helm", None))
            .chain(others)
            .map(|(manager, subresource)| ManagedFieldsEntry {
                manager: Some((*manager).to_owned()),
                operation: Some("Apply".to_owned()),
                subresource: subresource.map(str::to_owned),
                ..ManagedFieldsEntry::default()
            })
            .collect(),
    );
    cluster.put(&erase::<CustomResourceDefinition>(), live);
    if let Some(ours) = chart {
        let labels = ours.then(|| {
            BTreeMap::from([
                (COMPONENT.to_owned(), "velero".to_owned()),
                (MANAGED_BY.to_owned(), MANAGED_BY_ZEABUR.to_owned()),
            ])
        });
        cluster.put(
            &erase::<HelmChart>(),
            object(json!({
                "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
                "metadata": {"name": "velero", "namespace": CHART_NAMESPACE, "labels": labels},
                "spec": {"targetNamespace": "velero"},
            })),
        );
    }
    plan_in(
        &snapshot,
        &files,
        &cluster,
        Action::Install,
        "velero",
        &Values::new(),
        &[],
    )
}

fn backups_op(plan: &Plan) -> Op {
    (plan.steps.iter())
        .flat_map(|s| &s.writes)
        .find(|w| w.object.metadata.name.as_deref() == Some("backups.velero.io"))
        .unwrap()
        .op
        .clone()
}

/// Given a CRD that Helm made for a chart, when the install of its component is planned, then the
/// CRD release forces the apply over a `HelmChart` that the engine wrote. With no `HelmChart` it
/// does not force it, and a person takes over the fields of `helm`. A `HelmChart` that another
/// wrote refuses the plan. A CRD with fields of another manager is not forced either, except the
/// status, which the API server writes under the name of its binary.
#[test]
fn a_crd_that_helm_made_is_forced_only_for_a_chart_the_engine_wrote() {
    for api_server in ["kube-apiserver", "k3s"] {
        let plan = plan_velero_crds(Some(true), &[(api_server, Some("status"))]).unwrap();
        assert_eq!(backups_op(&plan), Op::Apply { force: true });
    }
    assert_eq!(
        backups_op(&plan_velero_crds(None, &[]).unwrap()),
        Op::Apply { force: false }
    );
    assert_eq!(
        backups_op(&plan_velero_crds(Some(true), &[("kubectl-edit", None)]).unwrap()),
        Op::Apply { force: false }
    );
    assert!(matches!(
        plan_velero_crds(Some(false), &[]),
        Err(PlanError::Foreign { .. })
    ));
}

/// Given a CRD that Helm created, by apply or by create, when the install is planned, then the
/// plan does not refuse it as foreign and applies it without force.
#[test]
fn a_crd_that_helm_made_is_applied_without_force() {
    for operation in ["Apply", "Update"] {
        let plan = plan_over_crd("helm", operation, false).unwrap();
        assert_eq!(crd_op(&plan), Op::Apply { force: false });
    }
}

/// Given the same CRD and a take-over of its place, when the install is planned, then the
/// plan forces the apply there.
#[test]
fn a_taken_over_crd_that_helm_made_is_forced() {
    let plan = plan_over_crd("helm", "Apply", true).unwrap();
    assert_eq!(crd_op(&plan), Op::Apply { force: true });
}

/// Given a CRD that another manager created, when the install is planned, then it is refused.
#[test]
fn a_crd_that_another_manager_made_is_refused() {
    assert!(matches!(
        plan_over_crd("kubectl", "Apply", false),
        Err(PlanError::Foreign { .. })
    ));
}

mod upgrade;
