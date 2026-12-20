//! What is installed of a component, which version, who manages it, and how it compares with the
//! version the catalog tested.
//!
//! # Where a version is read
//!
//! | Install | Version from | Compared with the tested version? |
//! |---|---|---|
//! | k3s packaged add-on (a `HelmChart` in `kube-system` whose chart is served from `/static/charts/`) | the chart file's name | no: "managed by k3s" |
//! | k3s packaged manifest (metrics-server on k3s, with no Helm evidence) | not read | no: "managed by k3s" |
//! | RKE2 packaged chart (a `HelmChart` the catalog names for `rke2`, such as `rke2-traefik`, with the `rke2.cattle.io/inject-cluster-config` annotation RKE2 puts on its own charts) | the `helm.cattle.io/chart-url` file name | no: "managed by RKE2" |
//! | k3s `HelmChart` from a repository | `spec.version` | yes |
//! | Helm (CLI or any tool that sets the label) | the workloads' `helm.sh/chart` label | yes |
//! | anything else (plain manifests, operators) | not read | no |
//!
//! **Add-ons k3s packages are never flagged.** k3s ships Traefik and metrics-server itself and
//! upgrades them with k3s [k3s-packaged]; its Traefik chart is a k3s build (`41.6.101+up41.6.1`)
//! that would otherwise look older than the catalog's `42.1.3`. They are "managed by k3s",
//! and upgrading k3s is the way to upgrade them. RKE2 does the same with its `rke2-` charts
//! (`rke2-traefik`, `rke2-metrics-server`, …), built into each release [rke2-charts]; they are
//! "managed by RKE2".
//!
//! **Helm release Secrets are never decoded.** The chart and its version are inside the encoded
//! release record; the Secret's `version` label is the release's revision, not the chart's version
//! [helm-secrets]. The `helm.sh/chart` label (`<chart>-<version>`) that charts put on their
//! workloads gives the version without reading any Secret. Image tags are not compared: an app
//! version (metrics-server `v0.9.0`) and a chart version (`3.14.0`) are different schemes.
//!
//! **The tested version is not "the latest".** It is the version the catalog pins and tests.
//!
//! [k3s-packaged]: https://github.com/k3s-io/k3s/tree/main/manifests
//! [rke2-charts]: https://github.com/rancher/rke2/blob/master/charts/build-chart.sh
//! [helm-secrets]: https://github.com/helm/helm/blob/main/pkg/storage/driver/util.go

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use zeabur_catalog_format::common::Distribution;
use zeabur_catalog_format::component::{Component, Release};

use crate::facts::ClusterFacts;
use crate::objects::{CHART_VERSION, COMPONENT, MANAGED_BY, MANAGED_BY_ZEABUR, RELEASE};

/// How a component was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstallSource {
    /// Packaged and upgraded by k3s.
    K3s,
    /// Packaged and upgraded by RKE2.
    Rke2,
    /// A `HelmChart` the engine wrote ([`MANAGED_BY`] `zeabur`), which the engine can remove.
    Zeabur,
    /// A k3s `HelmChart` object installing from a chart repository.
    HelmChart,
    /// A Helm release (found by its workloads' `helm.sh/chart` label).
    Helm,
    /// Anything else: plain manifests, an operator, a tool the engine does not read.
    Other,
}

/// The installed version against the tested one. An open set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ComponentUpgrade {
    /// The tested version.
    Current,
    /// Behind by a patch.
    BehindPatch,
    /// Behind by a minor.
    BehindMinor,
    /// Behind by a major: read the upgrade notes first.
    BehindMajor,
    /// Newer than the tested version.
    Ahead,
    /// The versions could not be compared.
    Unknown,
}

/// One installed component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    /// The catalog component (`traefik`).
    pub component: String,
    /// Its name for people (`Traefik Proxy`).
    pub display_name: String,
    /// How it was installed.
    pub source: InstallSource,
    /// Something of it other than its CRDs is on the cluster. A removal keeps the CRDs, so CRDs
    /// alone are what is left of a component, not a component that works.
    pub running: bool,
    /// The installed chart version, when it can be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The tool that manages it and upgrades it (`k3s`, `RKE2`): never flagged for an upgrade.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed_by: Option<String>,
    /// The packaged `HelmChart` in `kube-system` (`traefik`, `rke2-traefik`). A `HelmChartConfig`
    /// of the same name changes its values [k3s-helmchartconfig]. Absent when the distribution
    /// deploys the component as plain manifests, as k3s does with metrics-server.
    ///
    /// [k3s-helmchartconfig]: https://github.com/k3s-io/docs/blob/ecbbc13dce8d347cac529d6db585e5f647074edb/docs/add-ons/helm.md#customizing-packaged-components-with-helmchartconfig
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packaged_chart: Option<String>,
    /// The chart version the catalog tested, when it pins one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tested: Option<String>,
    /// The installed version against the tested one. Absent when it is managed by k3s or RKE2, or
    /// the version is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<ComponentUpgrade>,
    /// The steps the engine has not started, by release name ([`unstarted`]): until none is left,
    /// the component is not installed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unstarted: Vec<String>,
}

/// Charts k3s packages and upgrades itself, by catalog id.
const K3S_PACKAGED: &[&str] = &["traefik", "metrics-server"];

/// `major.minor.patch` of a chart version (`v1.21.2`, `41.7.1`, `41.6.101+up41.6.1`).
pub(crate) fn semver(text: &str) -> Option<(u64, u64, u64)> {
    let text = text.trim();
    let text = text.strip_prefix('v').unwrap_or(text);
    let core = text.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    Some((major, minor, patch))
}

/// How `installed` compares with `tested`.
#[must_use]
pub fn compare(installed: &str, tested: &str) -> ComponentUpgrade {
    let (Some(a), Some(b)) = (semver(installed), semver(tested)) else {
        return ComponentUpgrade::Unknown;
    };
    match a.cmp(&b) {
        Ordering::Equal => ComponentUpgrade::Current,
        Ordering::Greater => ComponentUpgrade::Ahead,
        Ordering::Less if a.0 < b.0 => ComponentUpgrade::BehindMajor,
        Ordering::Less if a.1 < b.1 => ComponentUpgrade::BehindMinor,
        Ordering::Less => ComponentUpgrade::BehindPatch,
    }
}

/// The chart version the catalog pins and tests: the version of the component's first chart
/// release whose chart (its last path segment) is one the component is detected by.
#[must_use]
pub fn tested_version(component: &Component) -> Option<String> {
    let detection = &component.detection;
    component
        .releases
        .iter()
        .filter_map(Release::helm)
        .find_map(|release| {
            let name = release.chart.rsplit('/').next().unwrap_or(&release.chart);
            detection
                .helm_charts
                .iter()
                .any(|c| c == name)
                .then(|| release.version.clone())
        })
}

/// The version in a k3s packaged chart's URL:
/// `https://%{KUBERNETES_API}%/static/charts/traefik-41.6.101+up41.6.1.tgz` → `41.6.101+up41.6.1`.
fn packaged_chart_version(url: &str, name: &str) -> Option<String> {
    let file = url.rsplit('/').next()?;
    let base = file.strip_suffix(".tgz")?;
    let version = base.strip_prefix(name)?.strip_prefix('-')?;
    (!version.is_empty()).then(|| version.to_owned())
}

/// The installation of the component `id`, which detection found; `distribution` is the
/// cluster's distribution.
#[must_use]
pub fn installation(
    id: &str,
    component: &Component,
    facts: &ClusterFacts,
    distribution: Option<Distribution>,
) -> Installation {
    let mut found = Installation {
        component: id.to_owned(),
        display_name: component.metadata.name.clone(),
        source: InstallSource::Other,
        running: false,
        version: None,
        managed_by: None,
        packaged_chart: None,
        tested: tested_version(component),
        upgrade: None,
        unstarted: Vec::new(),
    };
    if let Some(key) = written(facts)
        .into_iter()
        .find_map(|(key, written)| (written == id).then_some(key))
    {
        found.source = InstallSource::Zeabur;
        found.version = (facts.k3s_helm_chart_versions.get(&key))
            .or_else(|| facts.helm_release_labels.get(&key)?.get(CHART_VERSION))
            .cloned();
        found.upgrade = found
            .version
            .as_deref()
            .zip(found.tested.as_deref())
            .map(|(installed, tested)| compare(installed, tested));
        return found;
    }
    let detection = &component.detection;
    for name in detection.addons_on(Distribution::Rke2) {
        if let Some(url) = facts
            .rke2_packaged_charts
            .get(&format!("kube-system/{name}"))
        {
            found.source = InstallSource::Rke2;
            found.managed_by = Some("RKE2".to_owned());
            found.packaged_chart = Some(name.to_owned());
            found.version = packaged_chart_version(url, name);
            return found;
        }
    }
    for addon in detection.addons_on(Distribution::K3s) {
        let key = format!("kube-system/{addon}");
        let Some(chart) = facts.k3s_helm_charts.get(&key) else {
            continue;
        };
        if chart.contains("/static/charts/") {
            found.source = InstallSource::K3s;
            found.managed_by = Some("k3s".to_owned());
            found.packaged_chart = Some(addon.to_owned());
            found.version = packaged_chart_version(chart, addon);
            return found;
        }
        found.source = InstallSource::HelmChart;
        found.version = facts.k3s_helm_chart_versions.get(&key).cloned();
    }
    if found.version.is_none() {
        for chart in &detection.helm_charts {
            let version = facts.workload_labels.iter().find_map(|(_, labels)| {
                let rest = labels.get("helm.sh/chart")?.strip_prefix(chart.as_str())?;
                let version = rest.strip_prefix('-')?;
                semver(version).map(|_| version.to_owned())
            });
            if version.is_some() {
                found.source = InstallSource::Helm;
                found.version = version;
                break;
            }
        }
    }
    if found.version.is_none()
        && found.source == InstallSource::Other
        && distribution == Some(Distribution::K3s)
        && K3S_PACKAGED.contains(&id)
    {
        found.source = InstallSource::K3s;
        found.managed_by = Some("k3s".to_owned());
        return found;
    }
    found.upgrade = match (&found.version, &found.tested) {
        (Some(installed), Some(tested)) => Some(compare(installed, tested)),
        (Some(_), None) | (None, Some(_) | None) => None,
    };
    found
}

/// The components the engine installed, as `namespace/name` → component.
///
/// Each has a `HelmChart` the engine wrote or a Helm release a component Job labelled, and is
/// installed or being installed by the engine, whatever detection finds.
#[must_use]
pub fn written(facts: &ClusterFacts) -> BTreeMap<String, String> {
    facts
        .k3s_helm_chart_labels
        .iter()
        .chain(&facts.helm_release_labels)
        .filter(|(_, labels)| {
            labels
                .get(MANAGED_BY)
                .is_some_and(|m| m == MANAGED_BY_ZEABUR)
        })
        .filter_map(|(key, labels)| Some((key.clone(), labels.get(COMPONENT)?.clone())))
        .collect()
}

/// The steps of the component `id` that have not started: its chart releases with neither a
/// `HelmChart` the engine wrote nor a Helm release a component Job labelled.
///
/// A release whose `skipIfPresent` CRDs all exist is left out, as the install leaves it out.
#[must_use]
pub fn unstarted(id: &str, component: &Component, facts: &ClusterFacts) -> Vec<String> {
    let started: BTreeSet<&str> = (facts.k3s_helm_chart_labels.values())
        .chain(facts.helm_release_labels.values())
        .filter(|labels| {
            labels
                .get(MANAGED_BY)
                .is_some_and(|m| m == MANAGED_BY_ZEABUR)
                && labels.get(COMPONENT).is_some_and(|c| c == id)
        })
        .filter_map(|labels| labels.get(RELEASE).map(String::as_str))
        .collect();
    component
        .releases
        .iter()
        .filter(|r| r.helm().is_some())
        .filter(|r| {
            let skip = r.skip_if_present();
            skip.is_empty() || !skip.iter().all(|crd| facts.crds.contains(crd))
        })
        .filter_map(Release::name)
        .filter(|name| !started.contains(name))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::fixture;

    fn component(id: &str) -> Component {
        fixture::snapshot().components[id].declaration.clone()
    }

    fn found(id: &str, facts: &ClusterFacts, distribution: Distribution) -> Installation {
        installation(id, &component(id), facts, Some(distribution))
    }

    #[test]
    fn versions_compare_by_major_minor_and_patch() {
        assert_eq!(compare("v1.21.2", "v1.21.2"), ComponentUpgrade::Current);
        assert_eq!(compare("v1.19.1", "v1.21.2"), ComponentUpgrade::BehindMinor);
        assert_eq!(compare("40.0.0", "41.7.1"), ComponentUpgrade::BehindMajor);
        assert_eq!(compare("41.7.0", "41.7.1"), ComponentUpgrade::BehindPatch);
        assert_eq!(compare("42.0.0", "41.7.1"), ComponentUpgrade::Ahead);
        assert_eq!(compare("main", "41.7.1"), ComponentUpgrade::Unknown);
    }

    #[test]
    fn k3s_packaged_traefik_is_managed_by_k3s_and_never_flagged() {
        let mut facts = ClusterFacts {
            version: "v1.36.5+k3s1".to_owned(),
            ..ClusterFacts::default()
        };
        facts.k3s_helm_charts.insert(
            "kube-system/traefik".to_owned(),
            "https://%{KUBERNETES_API}%/static/charts/traefik-41.6.101+up41.6.1.tgz".to_owned(),
        );
        let traefik = found("traefik", &facts, Distribution::K3s);
        assert_eq!(traefik.source, InstallSource::K3s);
        assert_eq!(traefik.managed_by.as_deref(), Some("k3s"));
        assert_eq!(traefik.version.as_deref(), Some("41.6.101+up41.6.1"));
        assert_eq!(traefik.upgrade, None);
        assert_eq!(traefik.packaged_chart.as_deref(), Some("traefik"));
        let metrics = found("metrics-server", &facts, Distribution::K3s);
        assert_eq!(metrics.managed_by.as_deref(), Some("k3s"));
        assert_eq!(metrics.packaged_chart, None);
        assert_eq!(metrics.upgrade, None);
    }

    #[test]
    fn a_chart_the_engine_wrote_is_its_own_whatever_else_detection_finds() {
        let mut facts = ClusterFacts::default();
        facts.crds.insert("certificates.cert-manager.io".to_owned());
        let other = found("cert-manager", &facts, Distribution::K3s);
        assert_eq!(other.source, InstallSource::Other);

        let key = "kube-system/cert-manager".to_owned();
        facts.k3s_helm_chart_labels.insert(
            key.clone(),
            [
                (MANAGED_BY.to_owned(), MANAGED_BY_ZEABUR.to_owned()),
                (COMPONENT.to_owned(), "cert-manager".to_owned()),
            ]
            .into(),
        );
        facts
            .k3s_helm_chart_versions
            .insert(key, "v1.21.3".to_owned());
        let written = found("cert-manager", &facts, Distribution::K3s);
        assert_eq!(written.source, InstallSource::Zeabur);
        assert_eq!(written.version.as_deref(), Some("v1.21.3"));
    }

    #[test]
    fn a_helm_release_a_component_job_labelled_is_the_engines() {
        let mut facts = ClusterFacts::default();
        facts.crds.insert("certificates.cert-manager.io".to_owned());
        facts.helm_release_labels.insert(
            "cert-manager/cert-manager".to_owned(),
            [
                (MANAGED_BY.to_owned(), MANAGED_BY_ZEABUR.to_owned()),
                (COMPONENT.to_owned(), "cert-manager".to_owned()),
                (CHART_VERSION.to_owned(), "v1.21.3".to_owned()),
            ]
            .into(),
        );
        let written = found("cert-manager", &facts, Distribution::K3s);
        assert_eq!(written.source, InstallSource::Zeabur);
        assert_eq!(written.version.as_deref(), Some("v1.21.3"));
    }

    #[test]
    fn rke2_packaged_charts_are_managed_by_rke2_and_never_flagged() {
        let mut facts = ClusterFacts {
            version: "v1.36.5+rke2r1".to_owned(),
            ..ClusterFacts::default()
        };
        facts.rke2_packaged_charts.insert(
            "kube-system/rke2-traefik".to_owned(),
            "https://rke2-charts.rancher.io/assets/rke2-traefik/rke2-traefik-39.0.501+up39.0.5.tgz"
                .to_owned(),
        );
        facts
            .rke2_packaged_charts
            .insert("kube-system/rke2-metrics-server".to_owned(), String::new());
        facts.workload_labels.push((
            "Deployment".to_owned(),
            [(
                "helm.sh/chart".to_owned(),
                "metrics-server-3.12.200".to_owned(),
            )]
            .into(),
        ));
        let traefik = found("traefik", &facts, Distribution::Rke2);
        assert_eq!(traefik.source, InstallSource::Rke2);
        assert_eq!(traefik.managed_by.as_deref(), Some("RKE2"));
        assert_eq!(traefik.version.as_deref(), Some("39.0.501+up39.0.5"));
        assert_eq!(traefik.upgrade, None);
        assert_eq!(traefik.packaged_chart.as_deref(), Some("rke2-traefik"));
        let metrics = found("metrics-server", &facts, Distribution::Rke2);
        assert_eq!(metrics.source, InstallSource::Rke2);
        assert_eq!(
            metrics.packaged_chart.as_deref(),
            Some("rke2-metrics-server")
        );
        assert_eq!(metrics.version, None);
        assert_eq!(metrics.upgrade, None);
    }

    #[test]
    fn a_repository_helm_chart_is_compared() {
        let mut facts = ClusterFacts::default();
        facts
            .k3s_helm_charts
            .insert("kube-system/traefik".to_owned(), "traefik".to_owned());
        let tested = tested_version(&component("traefik")).unwrap();
        facts
            .k3s_helm_chart_versions
            .insert("kube-system/traefik".to_owned(), tested);
        let traefik = found("traefik", &facts, Distribution::K3s);
        assert_eq!(traefik.source, InstallSource::HelmChart);
        assert_eq!(traefik.upgrade, Some(ComponentUpgrade::Current));
    }

    #[test]
    fn the_steps_the_engine_has_not_written_are_unstarted() {
        let cert_manager = component("cert-manager");
        let mut facts = ClusterFacts::default();
        let all = unstarted("cert-manager", &cert_manager, &facts);
        let first = all.first().cloned().unwrap();
        facts.k3s_helm_chart_labels.insert(
            "kube-system/cert-manager".to_owned(),
            [
                (MANAGED_BY.to_owned(), MANAGED_BY_ZEABUR.to_owned()),
                (COMPONENT.to_owned(), "cert-manager".to_owned()),
                (RELEASE.to_owned(), first.clone()),
            ]
            .into(),
        );
        let left = unstarted("cert-manager", &cert_manager, &facts);
        assert!(!left.contains(&first));
        assert_eq!(left.len(), all.len() - 1);
        // A Helm release a component Job labelled starts its release too.
        let labelled = |release: &str| -> BTreeMap<String, String> {
            [
                (MANAGED_BY.to_owned(), MANAGED_BY_ZEABUR.to_owned()),
                (COMPONENT.to_owned(), "cert-manager".to_owned()),
                (RELEASE.to_owned(), release.to_owned()),
            ]
            .into()
        };
        facts.k3s_helm_chart_labels.clear();
        for name in &all {
            facts
                .helm_release_labels
                .insert(format!("cert-manager/{name}"), labelled(name));
        }
        assert_eq!(
            unstarted("cert-manager", &cert_manager, &facts),
            Vec::<String>::new()
        );
        // A chart of another component does not start this one.
        assert_eq!(
            unstarted("traefik", &component("traefik"), &facts),
            unstarted("traefik", &component("traefik"), &ClusterFacts::default())
        );
    }
}
