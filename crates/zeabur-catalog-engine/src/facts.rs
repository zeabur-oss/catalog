//! What the engine reads of a whole cluster to find which components it already runs.

use std::collections::{BTreeMap, BTreeSet};

/// Facts about the whole cluster, for capability detection.
///
/// The caller collects them. A probe the caller may not run finds nothing, so detection finds
/// less.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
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
    /// [helm-secrets].
    ///
    /// [helm-secrets]: https://github.com/helm/helm/blob/main/pkg/storage/driver/secrets.go
    pub helm_releases: BTreeSet<String>,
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
}
