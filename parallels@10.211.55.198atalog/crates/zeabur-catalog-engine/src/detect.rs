//! Which capabilities a cluster already has, found from each component's `detection`
//! [component-format] and the [`ClusterFacts`] the caller collected.
//!
//! Detection reports that an installation is there, without judging it against the catalog's
//! settings. Which component to suggest for a missing capability is the caller's choice.
//!
//! [component-format]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/component-format.mdx

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use zeabur_catalog_format::common::{Distribution, WorkloadKind};
use zeabur_catalog_format::component::{Component, Detection};

use crate::facts::ClusterFacts;
use crate::installed::{Installation, installation};

/// Whether a capability is present on the cluster, and on what evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capability {
    /// The capability (`ingress`, `certificates`, …).
    pub name: String,
    /// `true` when any component of it was found.
    pub existing: bool,
    /// What was found, one line per match (`Traefik Proxy: IngressClass controller
    /// traefik.io/ingress-controller`).
    pub evidence: Vec<String>,
    /// The ids of the catalog's components for it, in id order: what to install when it is
    /// missing.
    pub components: Vec<String>,
    /// The components found installed, with their versions and who manages them.
    pub installations: Vec<Installation>,
}

/// The shape of a cluster: `single-node` for one node (or when nodes cannot be counted),
/// `multi-node` otherwise.
#[must_use]
pub const fn profile(facts: &ClusterFacts) -> &'static str {
    match facts.nodes {
        Some(n) if n > 1 => "multi-node",
        Some(_) | None => "single-node",
    }
}

/// The distribution, from kube-apiserver's version (`v1.36.5+k3s1`).
#[must_use]
pub fn distribution(facts: &ClusterFacts) -> Option<Distribution> {
    if facts.version.contains("+k3s") {
        Some(Distribution::K3s)
    } else if facts.version.contains("+rke2") {
        Some(Distribution::Rke2)
    } else if facts.version.contains("+kubesolo") {
        Some(Distribution::Kubesolo)
    } else {
        None
    }
}

/// The Kubernetes kind of a workload the catalog detects a component by.
const fn workload_kind(kind: WorkloadKind) -> Option<&'static str> {
    match kind {
        WorkloadKind::DaemonSet => Some("DaemonSet"),
        WorkloadKind::Deployment => Some("Deployment"),
        WorkloadKind::StatefulSet => Some("StatefulSet"),
        WorkloadKind::Unknown => None,
    }
}

/// Each capability of `components`, a map of components by id: existing (with the evidence) or
/// not. A component that provides no capability is left out.
#[must_use]
pub fn detect<C: AsRef<Component>>(
    components: &BTreeMap<String, C>,
    facts: &ClusterFacts,
) -> Vec<Capability> {
    let mut capabilities: BTreeMap<String, Capability> = BTreeMap::new();
    for (id, component) in components {
        let component = component.as_ref();
        let Some(name) = component.capability() else {
            continue;
        };
        let capability = capabilities
            .entry(name.to_owned())
            .or_insert_with(|| Capability {
                name: name.to_owned(),
                existing: false,
                evidence: Vec::new(),
                components: Vec::new(),
                installations: Vec::new(),
            });
        let running = running(&component.detection, facts);
        let mut evidence = crds(&component.detection, facts);
        if !evidence.is_empty() || !running.is_empty() {
            capability.existing = true;
            capability.installations.push(Installation {
                running: !running.is_empty(),
                ..installation(id, component, facts, distribution(facts))
            });
        }
        evidence.extend(running);
        capability.evidence.extend(
            evidence
                .into_iter()
                .map(|e| format!("{}: {e}", component.metadata.name)),
        );
        capability.components.push(id.clone());
    }
    capabilities.into_values().collect()
}

/// The CRDs in `facts` that `detection` names.
#[must_use]
pub fn crds(detection: &Detection, facts: &ClusterFacts) -> Vec<String> {
    detection
        .crds
        .iter()
        .filter(|c| facts.crds.contains(*c))
        .map(|crd| format!("CustomResourceDefinition {crd}"))
        .collect()
}

/// Everything else in `facts` that matches `detection`: what goes away with the component.
#[must_use]
pub fn running(detection: &Detection, facts: &ClusterFacts) -> Vec<String> {
    let mut found: Vec<String> = detection
        .api_services
        .iter()
        .filter(|s| facts.api_services.contains(*s))
        .map(|service| format!("APIService {service}"))
        .collect();
    found.extend(
        detection
            .gateway_controllers
            .iter()
            .filter(|c| facts.gateway_controllers.contains(*c))
            .map(|controller| format!("GatewayClass controller {controller}")),
    );
    found.extend(
        detection
            .ingress_controllers
            .iter()
            .filter(|c| facts.ingress_controllers.contains(*c))
            .map(|controller| format!("IngressClass controller {controller}")),
    );
    for chart in &detection.helm_charts {
        // Release Secrets are never decoded, so the chart behind a release is unknown. A chart
        // is recognised by a release named after it (as `helm install <chart> <repo>/<chart>`
        // names it), or by the `helm.sh/chart` label (`<chart>-<version>`, the version
        // optionally prefixed with `v`) its workloads carry, which also finds releases named
        // otherwise.
        if let Some(release) = facts.helm_releases.iter().find(|r| {
            r.rsplit_once('/')
                .is_some_and(|(_, name)| name == chart.as_str())
        }) {
            found.push(format!("Helm release {release}"));
        } else if facts.workload_labels.iter().any(|(_, labels)| {
            labels
                .get("helm.sh/chart")
                .and_then(|label| label.strip_prefix(chart.as_str()))
                .and_then(|rest| rest.strip_prefix('-'))
                .map(|version| version.strip_prefix('v').unwrap_or(version))
                .is_some_and(|version| version.starts_with(|c: char| c.is_ascii_digit()))
        }) {
            found.push(format!("Helm chart {chart}"));
        }
    }
    found.extend(
        detection
            .addons_on(Distribution::K3s)
            .filter(|addon| {
                facts
                    .k3s_helm_charts
                    .contains_key(&format!("kube-system/{addon}"))
            })
            .map(|addon| format!("k3s add-on {addon}")),
    );
    found.extend(
        detection
            .addons_on(Distribution::Rke2)
            .filter(|addon| {
                facts
                    .rke2_packaged_charts
                    .contains_key(&format!("kube-system/{addon}"))
            })
            .map(|addon| format!("RKE2 add-on {addon}")),
    );
    for wanted in &detection.workloads {
        let Some(wanted_kind) = workload_kind(wanted.kind) else {
            continue;
        };
        if facts.workload_labels.iter().any(|(kind, labels)| {
            kind == wanted_kind
                && wanted
                    .labels
                    .iter()
                    .all(|(k, v)| labels.get(k).is_some_and(|value| value == v))
        }) {
            let selector: Vec<String> = wanted
                .labels
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            found.push(format!("{wanted_kind} with {}", selector.join(",")));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::fixture;

    #[test]
    fn every_component_parses_and_has_a_detection_rule() {
        let snapshot = fixture::snapshot();
        assert!(snapshot.problems.is_empty(), "{:?}", snapshot.problems);
        // The capability comes from `provides`, not from a folder.
        let traefik = &snapshot.components["traefik"].declaration;
        assert_eq!(traefik.capability(), Some("ingress"));
        for (id, file) in &snapshot.components {
            let d = &file.declaration.detection;
            let rules = d.crds.len()
                + d.api_services.len()
                + d.gateway_controllers.len()
                + d.ingress_controllers.len()
                + d.helm_charts.len()
                + d.addons.len()
                + d.workloads.len();
            assert!(rules > 0, "{id} has no detection rule");
            assert!(
                rules > d.crds.len(),
                "{id} is found only by CRDs, which outlive it"
            );
        }
    }

    fn k3s_defaults() -> ClusterFacts {
        let mut facts = ClusterFacts {
            version: "v1.36.5+k3s1".to_owned(),
            nodes: Some(1),
            ..ClusterFacts::default()
        };
        facts
            .ingress_controllers
            .insert("traefik.io/ingress-controller".to_owned());
        facts
            .k3s_helm_charts
            .insert("kube-system/traefik".to_owned(), "traefik".to_owned());
        facts
            .api_services
            .insert("v1beta1.metrics.k8s.io".to_owned());
        facts.workload_labels.push((
            "Deployment".to_owned(),
            BTreeMap::from([("k8s-app".to_owned(), "metrics-server".to_owned())]),
        ));
        facts
    }

    #[test]
    fn a_fresh_k3s_has_ingress_but_no_certificates() {
        let capabilities = detect(&fixture::snapshot().components, &k3s_defaults());
        let existing: Vec<&str> = capabilities
            .iter()
            .filter(|c| c.existing)
            .map(|c| c.name.as_str())
            .collect();
        assert!(existing.contains(&"ingress"), "{existing:?}");
        let ingress = capabilities.iter().find(|c| c.name == "ingress").unwrap();
        assert!(
            ingress
                .evidence
                .iter()
                .any(|e| e.contains("k3s add-on traefik"))
        );
        assert_eq!(ingress.installations[0].component, "traefik");
        assert!(ingress.installations[0].running);
        let certificates = capabilities
            .iter()
            .find(|c| c.name == "certificates")
            .unwrap();
        assert!(!certificates.existing);
        assert_eq!(certificates.components, ["cert-manager"]);
        let backup = capabilities
            .iter()
            .find(|c| c.name == "volume-backup")
            .unwrap();
        assert_eq!(backup.components, ["k8up", "velero"]);
    }

    #[test]
    fn crds_alone_are_a_capability_that_does_not_run() {
        let mut facts = ClusterFacts::default();
        facts.crds.insert("certificates.cert-manager.io".to_owned());
        let capabilities = detect(&fixture::snapshot().components, &facts);
        let certificates = capabilities
            .iter()
            .find(|c| c.name == "certificates")
            .unwrap();
        assert!(certificates.existing);
        assert!(!certificates.installations[0].running);
    }

    #[test]
    fn the_distribution_and_the_profile_come_from_the_facts() {
        let mut facts = ClusterFacts {
            version: "v1.35.7+kubesolo-v1.2.3".to_owned(),
            nodes: Some(1),
            ..ClusterFacts::default()
        };
        assert_eq!(distribution(&facts), Some(Distribution::Kubesolo));
        assert_eq!(profile(&facts), "single-node");
        facts.version = "v1.36.5+rke2r1".to_owned();
        facts.nodes = Some(3);
        assert_eq!(distribution(&facts), Some(Distribution::Rke2));
        assert_eq!(profile(&facts), "multi-node");
        facts.version = "v1.36.2".to_owned();
        facts.nodes = None;
        assert_eq!(distribution(&facts), None);
        assert_eq!(profile(&facts), "single-node");
    }

    #[test]
    fn a_helm_release_counts_by_its_release_name_only() {
        let detection = Detection {
            helm_charts: vec!["cert-manager".to_owned()],
            ..Detection::default()
        };
        let mut facts = ClusterFacts::default();
        facts
            .helm_releases
            .insert("cert-manager/cert-manager".to_owned());
        assert_eq!(
            running(&detection, &facts),
            ["Helm release cert-manager/cert-manager"]
        );
        // A release named otherwise says nothing about its chart, which is never decoded.
        let mut renamed = ClusterFacts::default();
        renamed.helm_releases.insert("security/certs".to_owned());
        assert_eq!(running(&detection, &renamed), Vec::<String>::new());
    }

    #[test]
    fn a_chart_is_recognised_by_its_workload_label_without_reading_secrets() {
        let mut facts = ClusterFacts::default();
        facts.workload_labels.push((
            "Deployment".to_owned(),
            BTreeMap::from([(
                "helm.sh/chart".to_owned(),
                "cert-manager-v1.19.1".to_owned(),
            )]),
        ));
        let detection = Detection {
            helm_charts: vec!["cert-manager".to_owned()],
            ..Detection::default()
        };
        assert_eq!(running(&detection, &facts), ["Helm chart cert-manager"]);
        // A different chart that shares the prefix does not count.
        let mut other = ClusterFacts::default();
        other.workload_labels.push((
            "Deployment".to_owned(),
            BTreeMap::from([(
                "helm.sh/chart".to_owned(),
                "cert-manager-webhook-1.0.0".to_owned(),
            )]),
        ));
        assert_eq!(running(&detection, &other), Vec::<String>::new());
    }
}
