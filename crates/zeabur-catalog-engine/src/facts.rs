//! What the engine reads of a whole cluster: the facts that find which components it already
//! runs, the resources it serves and the platform of its nodes.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::Resource as _;
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use k8s_openapi::api::core::v1::{Node, Secret};
use k8s_openapi::api::networking::v1::IngressClass;
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::kube_aggregator::pkg::apis::apiregistration::v1::APIService;
use kube_core::{ApiResource, DynamicObject, GroupVersionKind, Status};
use serde::Deserialize;
use serde_json::json;

use crate::cluster::{Cluster, ClusterError};
use crate::objects::{FailurePolicy, HelmChart, HelmChartConfig, ServedResource};

/// Facts about the whole cluster, for capability detection.
///
/// The caller collects them, or [`facts`] does. A probe the caller may not run finds nothing, so
/// detection finds less.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct ClusterFacts {
    /// kube-apiserver's `gitVersion`.
    pub version: String,
    /// How many nodes there are (`None` when nodes cannot be listed).
    pub nodes: Option<usize>,
    /// The names of installed `CustomResourceDefinition` objects.
    pub crds: BTreeSet<String>,
    /// The names of APIService objects (`v1beta1.metrics.k8s.io`, …).
    pub api_services: BTreeSet<String>,
    /// IngressClass controller names.
    pub ingress_controllers: BTreeSet<String>,
    /// GatewayClass controller names.
    pub gateway_controllers: BTreeSet<String>,
    /// Helm releases as `namespace/release`, from the `name` label of release Secrets
    /// (`owner=helm`). That label is the *release* name; the chart's name is only inside the
    /// encoded release record, which the engine never decodes, so it is not known here
    /// [helm-secrets]. A release whose newest record is `uninstalled` is not one of them.
    ///
    /// [helm-secrets]: https://github.com/helm/helm/blob/main/pkg/storage/driver/secrets.go
    pub helm_releases: BTreeSet<String>,
    /// The releases that `helm uninstall --keep-history` removed, as `namespace/release`. Nothing
    /// of them runs, but `helm install` refuses their names [helm-install].
    ///
    /// [helm-install]: https://github.com/helm/helm/blob/v4.0.0/pkg/action/install.go
    pub uninstalled_releases: BTreeSet<String>,
    /// k3s `HelmChart` objects (`kube-system/traefik`, …), as `namespace/name` → chart.
    pub k3s_helm_charts: BTreeMap<String, String>,
    /// The `spec.version` of those `HelmChart` objects that name one, as `namespace/name` →
    /// version.
    pub k3s_helm_chart_versions: BTreeMap<String, String>,
    /// The labels of those `HelmChart` objects, as `namespace/name` → labels.
    pub k3s_helm_chart_labels: BTreeMap<String, BTreeMap<String, String>>,
    /// The `HelmChart` objects RKE2 deploys from its own charts, which carry the
    /// `rke2.cattle.io/inject-cluster-config: "true"` annotation, as `namespace/name` → the
    /// `helm.cattle.io/chart-url` annotation (empty when absent) [rke2-charts].
    ///
    /// [rke2-charts]: https://github.com/rancher/rke2/blob/master/charts/build-chart.sh
    pub rke2_packaged_charts: BTreeMap<String, String>,
    /// The kind and the labels of every Deployment, StatefulSet and DaemonSet the caller can
    /// list, for detection by workload labels.
    pub workload_labels: Vec<(String, BTreeMap<String, String>)>,
    /// The probes kube-apiserver refused.
    pub unreadable: Vec<Unreadable>,
}

/// A probe that kube-apiserver refused with `401` or `403`.
#[derive(Debug, Clone, PartialEq)]
pub struct Unreadable {
    /// The resource, as `plural.group` (`customresourcedefinitions.apiextensions.k8s.io`), or
    /// the plural alone for the core group.
    pub resource: String,
    /// kube-apiserver's answer.
    pub status: Status,
}

/// What [`facts`] reads of a cluster.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct Facts {
    /// The facts for capability detection.
    pub cluster: ClusterFacts,
    /// Every resource the cluster serves.
    pub served: Vec<ServedResource>,
    /// The platform of the first node, `linux/<kubernetes.io/arch>`; `linux/amd64` when no
    /// node has the label.
    pub platform: String,
    /// The `kubernetes.io/arch` label of every node.
    pub architectures: BTreeSet<String>,
    /// The cluster's `HelmChartConfig` CRD has `spec.values` in a version it serves:
    /// helm-controller has it from v0.16.20.
    pub config_values: bool,
    /// The policy that keeps a failed release and that the CRD accepts: `retry`, or `abort` with
    /// an older helm-controller.
    pub failure_policy: FailurePolicy,
}

/// Reads [`Facts`] from `cluster`.
///
/// A probe that kube-apiserver refuses goes into [`ClusterFacts::unreadable`], and one whose API
/// is not served finds nothing. Node counts and platforms come from one list of the nodes:
/// when it is refused, [`ClusterFacts::nodes`] is `None` and the platform is `linux/amd64`.
///
/// # Errors
///
/// Any other error of a call, and an answer that does not decode.
pub async fn facts(cluster: &impl Cluster) -> Result<Facts, ClusterError> {
    let mut found = ClusterFacts {
        version: cluster.version().await?,
        ..ClusterFacts::default()
    };
    let unreadable = &mut found.unreadable;

    let nodes = probe(
        cluster.list_metadata(&erase::<Node>(), None, None).await,
        &erase::<Node>(),
        unreadable,
    )?;
    let crds = probe_metadata::<CustomResourceDefinition>(cluster, None, unreadable).await?;
    let api_services = probe_metadata::<APIService>(cluster, None, unreadable).await?;
    let ingress_classes =
        probe_objects::<IngressClass>(cluster, &erase::<IngressClass>(), unreadable).await?;
    let gateway_classes =
        probe_objects::<GatewayClass>(cluster, &gateway_classes(), unreadable).await?;
    let charts = probe_objects::<HelmChart>(cluster, &erase::<HelmChart>(), unreadable).await?;
    let releases = probe_metadata::<Secret>(cluster, Some("owner=helm"), unreadable).await?;
    let mut workloads = Vec::new();
    for (kind, resource) in [
        (Deployment::KIND, erase::<Deployment>()),
        (StatefulSet::KIND, erase::<StatefulSet>()),
        (DaemonSet::KIND, erase::<DaemonSet>()),
    ] {
        let listed = cluster.list_metadata(&resource, None, None).await;
        let metas = probe(listed, &resource, unreadable)?.unwrap_or_default();
        workloads.extend(
            metas
                .into_iter()
                .map(|m| (kind.to_owned(), m.labels.unwrap_or_default())),
        );
    }

    found.nodes = nodes.as_ref().map(Vec::len);
    let names = |metas: Vec<ObjectMeta>| metas.into_iter().filter_map(|m| m.name).collect();
    found.crds = names(crds);
    found.api_services = names(api_services);
    found.ingress_controllers = ingress_classes
        .into_iter()
        .filter_map(|c| c.spec?.controller)
        .collect();
    found.gateway_controllers = gateway_classes
        .into_iter()
        .filter_map(|c| c.spec?.controller_name)
        .collect();
    found.k3s_helm_chart_versions = chart_versions(&charts);
    found.k3s_helm_chart_labels = chart_labels(&charts);
    found.rke2_packaged_charts = rke2_packaged(&charts);
    found.k3s_helm_charts = charts
        .into_iter()
        .filter_map(|c| {
            let chart = c.spec.chart;
            (!chart.is_empty()).then(|| (key(&c.metadata), chart))
        })
        .collect();
    (found.uninstalled_releases, found.helm_releases) = releases_of(releases);
    found.workload_labels = workloads;

    let arch = |n: &ObjectMeta| n.labels.as_ref()?.get("kubernetes.io/arch").cloned();
    let nodes = nodes.unwrap_or_default();
    let platform = nodes
        .first()
        .and_then(arch)
        .map_or_else(|| "linux/amd64".to_owned(), |arch| format!("linux/{arch}"));
    let architectures = nodes.iter().filter_map(arch).collect();
    let (config_values, failure_policy) = config_crd(cluster).await?;
    Ok(Facts {
        cluster: found,
        served: cluster.served_resources().await?,
        platform,
        architectures,
        config_values,
        failure_policy,
    })
}

/// The uninstalled and the other Helm releases of the record Secrets `records`, as
/// `namespace/release`. Helm keeps one record for each revision, with its number and its status
/// as labels, so the newest one has the state of the release.
fn releases_of(records: Vec<ObjectMeta>) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut newest: BTreeMap<String, (u64, bool)> = BTreeMap::new();
    for record in records {
        let labels = record.labels.unwrap_or_default();
        let Some(name) = labels.get("name") else {
            continue;
        };
        let revision = labels
            .get("version")
            .and_then(|v| v.parse().ok())
            .unwrap_or_default();
        let uninstalled = labels.get("status").is_some_and(|s| s == "uninstalled");
        let state = newest
            .entry(format!("{}/{name}", record.namespace.unwrap_or_default()))
            .or_default();
        *state = (*state).max((revision, uninstalled));
    }
    let (uninstalled, installed): (Vec<_>, Vec<_>) = newest
        .into_iter()
        .partition(|(_, (_, uninstalled))| *uninstalled);
    let names = |releases: Vec<(String, _)>| releases.into_iter().map(|(name, _)| name).collect();
    (names(uninstalled), names(installed))
}

fn erase<K: kube_core::Resource<DynamicType = ()>>() -> ApiResource {
    ApiResource::erase::<K>(&())
}

/// What a list answered: `None` when kube-apiserver refused it, which goes into `unreadable`,
/// and nothing when the API is not served.
fn probe<T>(
    listed: Result<Vec<T>, ClusterError>,
    resource: &ApiResource,
    unreadable: &mut Vec<Unreadable>,
) -> Result<Option<Vec<T>>, ClusterError> {
    match listed {
        Ok(items) => Ok(Some(items)),
        Err(error) if error.is_not_found() => Ok(Some(Vec::new())),
        Err(ClusterError::Status(status)) if matches!(status.code, 401 | 403) => {
            let resource = if resource.group.is_empty() {
                resource.plural.clone()
            } else {
                format!("{}.{}", resource.plural, resource.group)
            };
            unreadable.push(Unreadable {
                resource,
                status: *status,
            });
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// The metadata of every object of `K` that matches `label_selector`, or none.
async fn probe_metadata<K: kube_core::Resource<DynamicType = ()>>(
    cluster: &impl Cluster,
    label_selector: Option<&str>,
    unreadable: &mut Vec<Unreadable>,
) -> Result<Vec<ObjectMeta>, ClusterError> {
    let resource = erase::<K>();
    let listed = cluster.list_metadata(&resource, None, label_selector).await;
    Ok(probe(listed, &resource, unreadable)?.unwrap_or_default())
}

/// Every object of `resource`, read as `T`, or none.
async fn probe_objects<T: serde::de::DeserializeOwned>(
    cluster: &impl Cluster,
    resource: &ApiResource,
    unreadable: &mut Vec<Unreadable>,
) -> Result<Vec<T>, ClusterError> {
    let listed = cluster.list(resource, None, None).await;
    probe(listed, resource, unreadable)?
        .unwrap_or_default()
        .iter()
        .map(parse)
        .collect()
}

fn parse<T: serde::de::DeserializeOwned>(object: &DynamicObject) -> Result<T, ClusterError> {
    serde_json::to_value(object)
        .and_then(serde_json::from_value)
        .map_err(|e| ClusterError::Decode(e.to_string()))
}

/// A Gateway API `GatewayClass` of `gateway.networking.k8s.io/v1`, with the one field the
/// engine reads.
#[derive(Deserialize)]
struct GatewayClass {
    spec: Option<GatewayClassSpec>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GatewayClassSpec {
    /// `spec.controllerName`.
    controller_name: Option<String>,
}

fn gateway_classes() -> ApiResource {
    ApiResource::from_gvk_with_plural(
        &GroupVersionKind::gvk("gateway.networking.k8s.io", "v1", "GatewayClass"),
        "gatewayclasses",
    )
}

/// What the cluster's `HelmChartConfig` CRD accepts in a version it serves: whether it has
/// `spec.values`, and the failure policy. helm-controller installs it with the `HelmChart` CRD,
/// which has the same policies.
async fn config_crd(cluster: &impl Cluster) -> Result<(bool, FailurePolicy), ClusterError> {
    let name = format!(
        "{}.{}",
        HelmChartConfig::URL_PATH_SEGMENT,
        HelmChartConfig::GROUP
    );
    let found = cluster
        .get(&erase::<CustomResourceDefinition>(), None, &name)
        .await?;
    let Some(found) = found else {
        return Ok((false, FailurePolicy::default()));
    };
    let crd: CustomResourceDefinition = parse(&found)?;
    let specs = || {
        crd.spec
            .versions
            .iter()
            .filter(|v| v.served)
            .filter_map(|v| {
                let schema = v.schema.as_ref()?.open_api_v3_schema.as_ref()?;
                schema.properties.as_ref()?.get("spec")?.properties.as_ref()
            })
    };
    let retry = specs()
        .filter_map(|p| p.get("failurePolicy")?.enum_.as_ref())
        .flatten()
        .any(|policy| policy.0 == json!(FailurePolicy::Retry));
    Ok((
        specs().any(|p| p.contains_key("values")),
        if retry {
            FailurePolicy::Retry
        } else {
            FailurePolicy::default()
        },
    ))
}

/// Whether the newest of a release's `records` has the status `failed`.
pub(crate) fn failed(records: &[ObjectMeta]) -> bool {
    let label = |record: &ObjectMeta, key: &str| record.labels.as_ref()?.get(key).cloned();
    records
        .iter()
        .max_by_key(|r| label(r, "version").and_then(|v| v.parse::<u64>().ok()))
        .is_some_and(|r| label(r, "status").as_deref() == Some("failed"))
}

/// `namespace/name` of an object.
fn key(metadata: &ObjectMeta) -> String {
    format!(
        "{}/{}",
        metadata.namespace.as_deref().unwrap_or_default(),
        metadata.name.as_deref().unwrap_or_default()
    )
}

/// The `HelmChart` objects RKE2 deploys from its own charts, as `namespace/name` → chart URL.
fn rke2_packaged(charts: &[HelmChart]) -> BTreeMap<String, String> {
    charts
        .iter()
        .filter_map(|c| {
            let annotations = c.metadata.annotations.as_ref()?;
            if annotations
                .get("rke2.cattle.io/inject-cluster-config")
                .map(String::as_str)
                != Some("true")
            {
                return None;
            }
            Some((
                key(&c.metadata),
                annotations
                    .get("helm.cattle.io/chart-url")
                    .cloned()
                    .unwrap_or_default(),
            ))
        })
        .collect()
}

/// The labels of each `HelmChart`, by `namespace/name`.
fn chart_labels(charts: &[HelmChart]) -> BTreeMap<String, BTreeMap<String, String>> {
    charts
        .iter()
        .map(|c| {
            (
                key(&c.metadata),
                c.metadata.labels.clone().unwrap_or_default(),
            )
        })
        .collect()
}

/// The `spec.version` of each `HelmChart` that names one, by `namespace/name`.
fn chart_versions(charts: &[HelmChart]) -> BTreeMap<String, String> {
    charts
        .iter()
        .filter_map(|c| Some((key(&c.metadata), c.spec.version.clone()?)))
        .filter(|(_, version)| !version.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_types,
        reason = "the cases are objects as JSON, the shape the API server gives"
    )]
    use k8s_openapi::api::core::v1::Namespace;
    use serde_json::{Value, json};

    use super::*;
    use crate::cluster::fake::{FakeCluster, ready};

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn chart(name: &str, annotations: &Value, spec: &Value) -> HelmChart {
        serde_json::from_value(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
            "metadata": {"name": name, "namespace": "kube-system", "annotations": annotations},
            "spec": spec,
        }))
        .unwrap()
    }

    /// A k3s cluster of two arm64 nodes with Traefik, a Helm release and helm-controller's
    /// `HelmChartConfig` CRD of v0.16.27.
    fn k3s() -> FakeCluster {
        let served = vec![ServedResource {
            group: "helm.cattle.io".to_owned(),
            version: "v1".to_owned(),
            resource: "helmcharts".to_owned(),
            kind: "HelmChart".to_owned(),
            namespaced: true,
            verbs: vec!["get".to_owned(), "list".to_owned()],
        }];
        let cluster = FakeCluster::new("v1.36.5+k3s1", served);
        let put = |resource: &ApiResource, value: Value| {
            cluster.put(resource, object(value));
        };
        for name in ["kube-system", "monitoring"] {
            put(
                &erase::<Namespace>(),
                json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": name}}),
            );
        }
        for name in ["a", "b"] {
            put(
                &erase::<Node>(),
                json!({"apiVersion": "v1", "kind": "Node",
                       "metadata": {"name": name, "labels": {"kubernetes.io/arch": "arm64"}}}),
            );
        }
        let values = json!({"type": "object",
            "properties": {"spec": {"type": "object", "properties": {"values": {"type": "object"}}}}});
        put(
            &erase::<CustomResourceDefinition>(),
            json!({"apiVersion": "apiextensions.k8s.io/v1", "kind": "CustomResourceDefinition",
                   "metadata": {"name": "helmchartconfigs.helm.cattle.io"},
                   "spec": {"group": "helm.cattle.io", "scope": "Namespaced",
                            "names": {"plural": "helmchartconfigs", "kind": "HelmChartConfig"},
                            "versions": [{"name": "v1", "served": true, "storage": true,
                                          "schema": {"openAPIV3Schema": values}}]}}),
        );
        put(
            &erase::<APIService>(),
            json!({"apiVersion": "apiregistration.k8s.io/v1", "kind": "APIService",
                   "metadata": {"name": "v1beta1.metrics.k8s.io"}}),
        );
        put(
            &erase::<IngressClass>(),
            json!({"apiVersion": "networking.k8s.io/v1", "kind": "IngressClass",
                   "metadata": {"name": "traefik"},
                   "spec": {"controller": "traefik.io/ingress-controller"}}),
        );
        put(
            &gateway_classes(),
            json!({"apiVersion": "gateway.networking.k8s.io/v1", "kind": "GatewayClass",
                   "metadata": {"name": "traefik"},
                   "spec": {"controllerName": "traefik.io/gateway-controller"}}),
        );
        put(
            &erase::<HelmChart>(),
            json!({"apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
                   "metadata": {"name": "traefik", "namespace": "kube-system",
                                "labels": {"app": "traefik"}},
                   "spec": {"chart": "https://%{KUBERNETES_API}%/static/charts/traefik-34.2.1+up34.2.0.tgz"}}),
        );
        for (name, owner) in [("vm.v1", "helm"), ("other", "someone")] {
            put(
                &erase::<Secret>(),
                json!({"apiVersion": "v1", "kind": "Secret",
                       "metadata": {"name": name, "namespace": "monitoring",
                                    "labels": {"owner": owner, "name": "vm"}}}),
            );
        }
        put(
            &erase::<StatefulSet>(),
            json!({"apiVersion": "apps/v1", "kind": "StatefulSet",
                   "metadata": {"name": "vm", "namespace": "monitoring",
                                "labels": {"helm.sh/chart": "victoria-metrics-single-0.9.0"}}}),
        );
        cluster
    }

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    /// Given a k3s cluster, when the engine reads its facts, then each probe finds what the
    /// cluster holds.
    #[test]
    fn facts_read_each_probe() {
        let cluster = k3s();
        let read = ready(facts(&cluster)).unwrap();
        let found = &read.cluster;
        assert_eq!(found.version, "v1.36.5+k3s1");
        assert_eq!(found.nodes, Some(2));
        assert_eq!(found.crds, names(&["helmchartconfigs.helm.cattle.io"]));
        assert_eq!(found.api_services, names(&["v1beta1.metrics.k8s.io"]));
        assert_eq!(
            found.ingress_controllers,
            names(&["traefik.io/ingress-controller"])
        );
        assert_eq!(
            found.gateway_controllers,
            names(&["traefik.io/gateway-controller"])
        );
        assert!(found.k3s_helm_charts.contains_key("kube-system/traefik"));
        assert_eq!(
            found.k3s_helm_chart_labels["kube-system/traefik"].get("app"),
            Some(&"traefik".to_owned())
        );
        assert_eq!(found.helm_releases, names(&["monitoring/vm"]));
        let chart = (
            "helm.sh/chart".to_owned(),
            "victoria-metrics-single-0.9.0".to_owned(),
        );
        assert_eq!(
            found.workload_labels,
            [("StatefulSet".to_owned(), BTreeMap::from([chart]))]
        );
        assert_eq!(found.unreadable, []);
        assert_eq!(read.served, cluster.served);
        assert_eq!(read.platform, "linux/arm64");
        assert_eq!(read.architectures, names(&["arm64"]));
        assert!(read.config_values);
    }

    /// The caller awaits the facts on a runtime that moves tasks between threads.
    #[test]
    fn the_facts_can_move_between_threads() {
        fn send<T: Send>(_: &T) {}
        send(&facts(&k3s()));
    }

    /// Given a caller that may not list nodes or Secrets, when the engine reads the facts, then
    /// those probes are unreadable, the platform is `linux/amd64`, and the other probes read.
    #[test]
    fn a_refused_probe_is_unreadable_and_the_rest_read() {
        let cluster = k3s();
        cluster.refuse(&erase::<Node>());
        cluster.refuse(&erase::<Secret>());
        let read = ready(facts(&cluster)).unwrap();
        let refused: Vec<(&str, u16)> = (read.cluster.unreadable.iter())
            .map(|u| (u.resource.as_str(), u.status.code))
            .collect();
        assert_eq!(refused, [("nodes", 403), ("secrets", 403)]);
        assert_eq!(read.cluster.nodes, None);
        assert!(read.cluster.helm_releases.is_empty());
        assert_eq!(read.platform, "linux/amd64");
        assert!(read.architectures.is_empty());
        assert!(
            read.cluster
                .k3s_helm_charts
                .contains_key("kube-system/traefik")
        );
    }

    /// Given the records Helm keeps of releases, when the engine reads the facts, then a release
    /// whose newest record is `uninstalled` is not one of the installed ones. The newest has the
    /// highest number, not the last name.
    #[test]
    fn a_release_that_helm_uninstalled_is_not_installed() {
        let cluster = k3s();
        for (name, version, status) in [
            ("gone", 9, "superseded"),
            ("gone", 10, "uninstalled"),
            ("back", 9, "uninstalled"),
            ("back", 10, "deployed"),
            ("failed", 1, "failed"),
        ] {
            cluster.put(
                &erase::<Secret>(),
                object(json!({"apiVersion": "v1", "kind": "Secret",
                    "metadata": {"name": format!("sh.helm.release.v1.{name}.v{version}"),
                                 "namespace": "apps",
                                 "labels": {"owner": "helm", "name": name, "status": status,
                                            "version": version.to_string()}}})),
            );
        }
        let found = ready(facts(&cluster)).unwrap().cluster;
        assert_eq!(
            found.helm_releases,
            names(&["apps/back", "apps/failed", "monitoring/vm"])
        );
    }

    /// Given a refusal of the CRD the engine reads by name, when the engine reads the facts,
    /// then it fails with the refusal.
    #[test]
    fn a_refused_read_by_name_fails_the_facts() {
        let cluster = k3s();
        cluster.refuse(&erase::<CustomResourceDefinition>());
        assert!(ready(facts(&cluster)).is_err_and(|e| e.is_refused()));
    }

    /// Given no `HelmChartConfig` CRD, or one older than helm-controller v0.16.20, when the
    /// engine reads the facts, then the cluster has no `spec.values`.
    #[test]
    fn config_values_need_the_field_in_a_served_version() {
        let crds = erase::<CustomResourceDefinition>();
        let none = FakeCluster::new("v1.36.5+k3s1", Vec::new());
        assert_eq!(ready(config_crd(&none)), Ok((false, FailurePolicy::Abort)));
        let old = k3s();
        let mut crd = (old.object(&crds, None, "helmchartconfigs.helm.cattle.io")).unwrap();
        crd.data["spec"]["versions"][0]["schema"]["openAPIV3Schema"]["properties"]["spec"]["properties"] =
            json!({"valuesContent": {"type": "string"}});
        old.put(&crds, crd);
        assert_eq!(ready(config_crd(&old)), Ok((false, FailurePolicy::Abort)));
    }

    #[test]
    fn a_chart_keeps_its_version() {
        let charts = [
            chart(
                "traefik",
                &json!({}),
                &json!({"chart": "traefik", "version": "34.2.0"}),
            ),
            chart("bare", &json!({}), &json!({"chartContent": "H4sI"})),
        ];
        let versions = chart_versions(&charts);
        assert_eq!(
            versions.get("kube-system/traefik").map(String::as_str),
            Some("34.2.0")
        );
        assert!(!versions.contains_key("kube-system/bare"));
    }

    #[test]
    fn only_charts_rke2_marks_as_its_own_count_as_rke2_packaged() {
        let url = "https://rke2-charts.rancher.io/assets/rke2-metrics-server/rke2-metrics-server-3.12.200.tgz";
        let annotations = json!({
            "rke2.cattle.io/inject-cluster-config": "true",
            "helm.cattle.io/chart-url": url,
        });
        let content = json!({"chartContent": "H4sI"});
        let charts = [
            chart("rke2-metrics-server", &annotations, &content),
            chart("rke2-traefik", &json!({}), &content),
        ];
        let packaged = rke2_packaged(&charts);
        assert_eq!(
            packaged
                .get("kube-system/rke2-metrics-server")
                .map(String::as_str),
            Some(url)
        );
        assert!(!packaged.contains_key("kube-system/rke2-traefik"));
    }
}
