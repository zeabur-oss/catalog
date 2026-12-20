//! What installing or removing a catalog component writes.
//!
//! An install is a list of [`Step`]s, one per release, in the catalog's install order
//! [installers]: the components the asked one needs and does not find on the cluster, then it.
//! The caller's own steps of a component come after its releases.
//!
//! A chart release's values are its own, then its profile's, then the `contributes` of every
//! component the engine wrote or installs that targets it, merged in id order [releases], then
//! its inputs. Every plan computes them, so upgrading a release keeps what others add to it.
//! Installing a contributor adds a step that writes its target again: the `HelmChart` the engine
//! wrote, or, for a chart the distribution packages, a `HelmChartConfig` of the same name
//! [k3s-config]. If the upstream chart major matches the catalog chart major, the config merges
//! the target's values and contributions in that order. Otherwise the engine refuses the change.
//! Removing the last contribution writes an empty config to restore the distribution's
//! defaults. The caller waits for helm-controller to apply it before removing the contributor's
//! objects, then deletes the config. A contribution to a component that is not installed waits
//! until the engine installs it.
//!
//! [installers]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/installers.mdx
//! [releases]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/releases.mdx
//! [k3s-config]: https://docs.k3s.io/add-ons/helm#customizing-packaged-components-with-helmchartconfig

#![expect(clippy::disallowed_types, reason = "Helm values of any chart's shape")]

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use zeabur_catalog_format::Contributions;
use zeabur_catalog_format::common::{Architecture, Reference};
use zeabur_catalog_format::component::Release;
use zeabur_catalog_format::values::merge as merge_values;

use crate::inputs::{
    InputError, InputState, Inputs, ReleaseSettings, Resolved, SecretValue, fixed_addresses,
    inline_settings, resolve, secret_key,
};
use crate::installed::semver;
use crate::objects::{
    CATALOG_VERSION, CHART_NAMESPACE, FIELD_MANAGER, HelmChartConfig, HelmChartConfigSpec,
    SETTINGS_FIELD_MANAGER,
};
use crate::pod_security::Level;
use crate::settings::SettingsProblem;
use crate::snapshot::{ComponentFile, Snapshot};
use crate::steps::{
    Desired, Manifests, Step, chart_of, config_of, dynamic, label_release, mark, release_steps,
    steps_of, values_content, yaml_values,
};

/// A chart the distribution installs in `kube-system`.
#[derive(Debug, Clone)]
pub struct PackagedChart {
    name: String,
    config_owned_elsewhere: bool,
    upstream_version: Option<String>,
}

impl PackagedChart {
    /// Read the upstream version from the packaged version, if known.
    #[must_use]
    pub fn new(name: String, version: Option<&str>) -> Self {
        Self {
            name,
            config_owned_elsewhere: false,
            upstream_version: version
                .map(|v| v.split_once("+up").map_or(v, |(_, up)| up).to_owned()),
        }
    }

    /// The name of the packaged chart and its corresponding config.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Leave the existing `HelmChartConfig` in place because someone else wrote it.
    pub const fn keep_config(&mut self) {
        self.config_owned_elsewhere = true;
    }
}

/// The cluster an install is for.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    /// `k3s`, `rke2` or `kubesolo`; `None` for any other cluster.
    pub distribution: Option<&'a str>,
    /// The nodes' platform, `linux/amd64`.
    pub platform: &'a str,
    /// The CPU architectures of the nodes, such as `amd64`; empty when the nodes are not known.
    pub architectures: &'a BTreeSet<String>,
    /// kube-apiserver's `gitVersion`, `v1.36.5+k3s1`.
    pub kube_version: &'a str,
    /// The capabilities the cluster has.
    pub capabilities: &'a BTreeSet<String>,
    /// The components the cluster has.
    pub components: &'a BTreeSet<String>,
    /// The components the engine wrote, finished or not; [`install`] plans them again so that
    /// one it began is finished.
    pub written: &'a BTreeSet<String>,
    /// The components the distribution packages, with their `HelmChart` in `kube-system`.
    pub packaged: &'a BTreeMap<String, PackagedChart>,
    /// The labels the caller adds to each namespace an install writes.
    pub namespace_labels: &'a BTreeMap<String, String>,
}

/// What to know before installing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// The catalog's e2e has not passed the component on this distribution and platform.
    Untested {
        /// The component.
        component: String,
    },
    /// The component's namespaces run pods with more than the `restricted` Pod Security level.
    Privileged {
        /// The component.
        component: String,
        /// `baseline` or `privileged`.
        level: Level,
    },
    /// Another tool installed a component that the install adds values to, so the install
    /// leaves it as it is.
    Unchanged {
        /// The component.
        component: String,
        /// Every value the engine's components add to it, as YAML, for the person to add.
        values: String,
    },
    /// The component runs on some of the nodes' architectures only.
    SomeNodes {
        /// The component.
        component: String,
        /// The architectures of nodes it does not run on.
        others: Vec<String>,
        /// Every chart release of it selects nodes by `kubernetes.io/arch`. When false, its pods
        /// can go to nodes it does not run on.
        selected: bool,
    },
}

/// An install.
#[derive(Debug, Clone, PartialEq)]
pub struct Install {
    /// The components it installs, in order: the ones needed, then the one asked for.
    pub components: Vec<String>,
    /// The releases, in order.
    pub steps: Vec<Step>,
    /// What to know.
    pub warnings: Vec<Warning>,
    /// The person's layer of each chart release of its components, in order.
    pub settings: Vec<ReleaseSettings>,
    /// The Secret keys of its components, in order.
    pub secrets: Vec<SecretValue>,
}

impl Install {
    /// The refusal of the first required Secret key without a value, else of the first release
    /// whose values fail its `settings`.
    #[must_use]
    pub fn missing(&self) -> Option<Refusal> {
        let secret = self
            .secrets
            .iter()
            .find(|s| s.state == InputState::Missing)
            .map(|s| Refusal::Missing {
                component: s.component.clone(),
                input: secret_key(&s.secret),
            });
        secret.or_else(|| {
            self.settings.iter().find_map(|r| {
                r.problems.first().map(|problem| Refusal::Invalid {
                    component: r.component.clone(),
                    release: r.release.clone(),
                    problem: problem.clone(),
                })
            })
        })
    }
}

/// What a component uses that the engine cannot install yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Unsupported {
    /// It adds values to other components' releases and has no Helm chart: the engine knows the
    /// components it installed by their `HelmChart`s, so its values would leave their targets
    /// when they are written again.
    ContributesWithoutChart,
    /// It has a release type, a Pod Security level or a way to generate an input that this
    /// build does not know.
    NewerRelease,
    /// Its file in the catalog release the caller read does not decode.
    Unreadable,
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ContributesWithoutChart => {
                "adds values to other components but has no Helm chart"
            }
            Self::NewerRelease => "needs something this version does not know",
            Self::Unreadable => "has a catalog file this version cannot read",
        })
    }
}

/// Why a component cannot be installed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The catalog has no such component.
    #[error("Zeabur Catalog has no component {0}")]
    Unknown(String),
    /// The engine cannot install it yet.
    #[error("this version cannot install {component} yet: it {why}")]
    Unsupported {
        /// The component.
        component: String,
        /// What it uses.
        why: Unsupported,
    },
    /// Its catalog file does not read.
    #[error("Zeabur Catalog's file of {component} does not read: {message}")]
    Broken {
        /// The component.
        component: String,
        /// Why.
        message: String,
    },
    /// A required Secret key has no value.
    #[error("{component} needs a value for the Secret key {input}.")]
    Missing {
        /// The component.
        component: String,
        /// The key, `namespace/name/key`.
        input: String,
    },
    /// The values of a release fail its `settings`.
    #[error("the {release} release of {component}: {problem}.")]
    Invalid {
        /// The component.
        component: String,
        /// The release.
        release: String,
        /// The first problem.
        problem: SettingsProblem,
    },
    /// The catalog does not offer it here.
    #[error("Zeabur Catalog does not offer {component} on {place}")]
    NotHere {
        /// The component.
        component: String,
        /// The distribution, Kubernetes version or architectures.
        place: String,
    },
    /// No component provides a capability it needs.
    #[error("no component of Zeabur Catalog provides {0}")]
    NoProvider(String),
    /// The packaged chart has a different or unknown major version.
    #[error(
        "The cluster packages {component} as chart {packaged}, and Zeabur Catalog writes its \
         values for chart {catalog}."
    )]
    PackagedChartVersion {
        /// The target component.
        component: String,
        /// The packaged chart's upstream version, or `unknown`.
        packaged: String,
        /// The catalog chart version.
        catalog: String,
    },
}

impl From<InputError> for Refusal {
    fn from(error: InputError) -> Self {
        Self::Broken {
            component: error.component,
            message: error.message,
        }
    }
}

/// What the component `id` of `snapshot` uses that the engine cannot install yet, wherever it is
/// installed; `None` for a component `snapshot` does not list.
#[must_use]
pub fn unsupported_in(snapshot: &Snapshot, id: &str) -> Option<Unsupported> {
    if snapshot.problems.contains_key(id) {
        return Some(Unsupported::Unreadable);
    }
    snapshot.components.get(id).and_then(unsupported)
}

/// The file of the component `id`, or why there is none to install.
fn file_of<'a>(snapshot: &'a Snapshot, id: &str) -> Result<&'a ComponentFile, Refusal> {
    snapshot.components.get(id).ok_or_else(|| {
        if snapshot.problems.contains_key(id) {
            Refusal::Unsupported {
                component: id.to_owned(),
                why: Unsupported::Unreadable,
            }
        } else {
            Refusal::Unknown(id.to_owned())
        }
    })
}

/// What `file` uses that the engine cannot install yet, wherever it is installed.
#[must_use]
pub fn unsupported(file: &ComponentFile) -> Option<Unsupported> {
    let d = &file.declaration;
    if !d.contributes.is_empty() && !d.releases.iter().any(|r| r.helm().is_some()) {
        return Some(Unsupported::ContributesWithoutChart);
    }
    (!d.known()).then_some(Unsupported::NewerRelease)
}

/// The components installing `id` on `target` installs, in order: the ones it needs and the
/// cluster lacks, then `id`.
///
/// # Errors
///
/// The component or one it needs is unknown, not offered here, or uses what the engine cannot
/// install yet.
pub fn components(
    snapshot: &Snapshot,
    id: &str,
    target: &Target<'_>,
) -> Result<Vec<String>, Refusal> {
    let mut order = Vec::new();
    install_order(snapshot, id, target, &mut order, &mut BTreeSet::new())?;
    for component in &order {
        let file = file_of(snapshot, component)?;
        check(file, target)?;
    }
    Ok(order)
}

/// What `contributors` of `snapshot` add to other components' releases.
fn contributions_of(snapshot: &Snapshot, contributors: &BTreeSet<String>) -> Contributions {
    Contributions::of(
        &snapshot.components,
        contributors.iter().map(String::as_str),
    )
}

/// How to install `id` on `target` with `inputs` and the files of its manifest releases.
///
/// `extra` holds the caller's own steps of each component, by id; each component's go after its
/// releases. `random` fills its buffer with random bytes for the generated inputs.
///
/// A required Secret key without a value is [`InputState::Missing`], and values that fail a
/// release's `settings` are its `problems`. [`Install::missing`] refuses both, so a plan can
/// still show the form.
///
/// # Errors
///
/// - [`components`] refuses the request.
/// - A catalog file does not read.
/// - A file of `manifests` is missing.
/// - The major version of a packaged chart does not match.
/// - `random` fails.
pub fn install(
    snapshot: &Snapshot,
    id: &str,
    target: &Target<'_>,
    manifests: &Manifests,
    inputs: Inputs<'_>,
    extra: &BTreeMap<String, Vec<Step>>,
    random: &mut impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<Install, Refusal> {
    let order = components(snapshot, id, target)?;
    let version = &snapshot.index.catalog.version;
    let installed: BTreeSet<String> = target.written.iter().chain(&order).cloned().collect();
    let contributions = contributions_of(snapshot, &installed);
    // A component installed in this plan is written again like one the engine wrote before.
    let after = Target {
        written: &installed,
        ..*target
    };
    let mut earlier: BTreeSet<String> = target
        .written
        .difference(&order.iter().cloned().collect())
        .cloned()
        .collect();
    let mut steps = Vec::new();
    let mut warnings = Vec::new();
    let mut settings = Vec::new();
    let mut secrets = Vec::new();
    let mut picked = fixed_addresses(snapshot, &order, inputs);
    for (i, component) in order.iter().enumerate() {
        let file = file_of(snapshot, component)?;
        if let Some(distribution) = target.distribution
            && !file.tested_on(&snapshot.index).iter().any(|t| {
                t.distribution.as_str() == distribution
                    && t.platforms.iter().any(|p| p == target.platform)
            })
        {
            warnings.push(Warning::Untested {
                component: component.clone(),
            });
        }
        let level = Level::of(file.declaration.security.pod_security).ok_or_else(|| {
            Refusal::Unsupported {
                component: component.clone(),
                why: Unsupported::NewerRelease,
            }
        })?;
        if level != Level::Restricted {
            warnings.push(Warning::Privileged {
                component: component.clone(),
                level,
            });
        }
        let own = resolve(file, inputs, &mut picked, random)?;
        warnings.extend(some_nodes(component, file, &own, target.architectures));
        // Only the components before it add values: a contributor's objects are not there yet.
        steps.extend(steps_of(
            file,
            version,
            manifests,
            &own,
            &contributions_of(snapshot, &earlier),
            target.namespace_labels,
            extra.get(component).map_or(&[], Vec::as_slice),
        )?);
        earlier.insert(component.clone());
        for c in &file.declaration.contributes {
            let (to, release) = (&c.target.component, &c.target.release);
            let again = |id: &String| {
                snapshot.components.get(id).is_some_and(|f| {
                    f.declaration
                        .contributes
                        .iter()
                        .any(|o| o.target == c.target)
                })
            };
            // A target installed later has the values in its own step, and a later contributor
            // writes it again once for all.
            if order.iter().skip(i + 1).any(|o| o == to || again(o)) {
                continue;
            }
            let values = contributions.to(to, release);
            let rewritten = rewrite(
                snapshot,
                &after,
                to,
                release,
                manifests,
                &contributions,
                inputs,
            )?;
            if rewritten.is_empty()
                && (target.components.contains(to) || target.packaged.contains_key(to))
            {
                warnings.push(Warning::Unchanged {
                    component: to.clone(),
                    values: yaml_values(&values).map_err(broken(&file.id))?,
                });
            }
            steps.extend(rewritten);
        }
        settings.extend(own.releases);
        secrets.extend(own.secrets);
    }
    Ok(Install {
        components: order,
        steps,
        warnings,
        settings,
        secrets,
    })
}

/// Appends what installing `id` installs: what it needs and the cluster lacks, then `id`.
fn install_order(
    snapshot: &Snapshot,
    id: &str,
    target: &Target<'_>,
    order: &mut Vec<String>,
    visiting: &mut BTreeSet<String>,
) -> Result<(), Refusal> {
    if order.iter().any(|c| c == id) || !visiting.insert(id.to_owned()) {
        return Ok(());
    }
    let file = file_of(snapshot, id)?;
    for reference in &file.declaration.requires {
        let needed = match reference {
            Reference::Component(component)
                if target.components.contains(component) && !target.written.contains(component) =>
            {
                continue;
            }
            Reference::Component(component) => component.clone(),
            Reference::Capability(capability) => {
                match written_provider(snapshot, target, capability) {
                    Some(id) => id,
                    None if target.capabilities.contains(capability) => continue,
                    None => snapshot
                        .provider(capability)
                        .map(|c| c.id.clone())
                        .ok_or_else(|| Refusal::NoProvider(capability.clone()))?,
                }
            }
        };
        install_order(snapshot, &needed, target, order, visiting)?;
    }
    order.push(id.to_owned());
    Ok(())
}

/// The component the engine wrote that provides `capability`.
fn written_provider(snapshot: &Snapshot, target: &Target<'_>, capability: &str) -> Option<String> {
    target
        .written
        .iter()
        .find(|id| {
            snapshot
                .components
                .get(*id)
                .is_some_and(|f| f.declaration.capability() == Some(capability))
        })
        .cloned()
}

/// Whether nodes of `architectures` can run something that lists `listed`: an empty list runs
/// on each architecture, and nodes that are not known pass.
#[must_use]
pub fn runs_on(listed: &[Architecture], architectures: &BTreeSet<String>) -> bool {
    listed.is_empty()
        || architectures.is_empty()
        || listed
            .iter()
            .filter(|a| **a != Architecture::Unknown)
            .any(|a| architectures.contains(a.as_str()))
}

/// The architectures of `nodes` that are not in `listed`, sorted; empty when `listed` is empty
/// (each architecture) or the nodes are not known.
#[must_use]
pub fn other_architectures<'a>(
    listed: impl IntoIterator<Item = &'a str>,
    nodes: &BTreeSet<String>,
) -> Vec<String> {
    let listed: BTreeSet<&str> = listed.into_iter().filter(|a| *a != "unknown").collect();
    if listed.is_empty() {
        return Vec::new();
    }
    nodes
        .iter()
        .filter(|a| !listed.contains(a.as_str()))
        .cloned()
        .collect()
}

/// The warning for `component` when it runs on some of `nodes` only.
fn some_nodes(
    component: &str,
    file: &ComponentFile,
    own: &Resolved,
    nodes: &BTreeSet<String>,
) -> Option<Warning> {
    let listed = file
        .declaration
        .architectures
        .iter()
        .copied()
        .map(Architecture::as_str);
    let others = other_architectures(listed, nodes);
    (!others.is_empty()).then(|| Warning::SomeNodes {
        component: component.to_owned(),
        others,
        selected: own.releases.iter().any(|r| helm(file, r))
            && own.releases.iter().filter(|r| helm(file, r)).all(|r| {
                selects_architecture(&Value::Object(r.catalog.clone()))
                    || selects_architecture(&Value::Object(r.layer.clone()))
            }),
    })
}

/// Whether `settings` are those of a chart release of `file`.
fn helm(file: &ComponentFile, settings: &ReleaseSettings) -> bool {
    file.declaration
        .release(&settings.release)
        .and_then(Release::helm)
        .is_some()
}

/// Whether every pod spec in `value` selects nodes by `kubernetes.io/arch`.
///
/// `value` is Helm values or an object with pod specs. A pod spec selects in a `nodeSelector` or
/// a node affinity. Values without a pod spec select when a `nodeSelector` anywhere in them names
/// the label.
#[must_use]
pub fn selects_architecture(value: &Value) -> bool {
    /// Whether a key or a string anywhere in `value` is the label.
    fn names_label(value: Option<&Value>) -> bool {
        const LABEL: &str = "kubernetes.io/arch";
        match value {
            Some(Value::String(text)) => text == LABEL,
            Some(Value::Object(map)) => map
                .iter()
                .any(|(key, v)| key == LABEL || names_label(Some(v))),
            Some(Value::Array(items)) => items.iter().any(|v| names_label(Some(v))),
            Some(Value::Null | Value::Bool(_) | Value::Number(_)) | None => false,
        }
    }
    fn pod_specs<'a>(value: &'a Value, found: &mut Vec<&'a Map<String, Value>>) {
        match value {
            Value::Object(map) if map.contains_key("containers") => found.push(map),
            Value::Object(map) => map.values().for_each(|v| pod_specs(v, found)),
            Value::Array(items) => items.iter().for_each(|v| pod_specs(v, found)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }
    fn selectors(value: &Value) -> bool {
        match value {
            Value::Object(map) => map
                .iter()
                .any(|(key, v)| (key == "nodeSelector" && names_label(Some(v))) || selectors(v)),
            Value::Array(items) => items.iter().any(selectors),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => false,
        }
    }
    let mut specs = Vec::new();
    pod_specs(value, &mut specs);
    if specs.is_empty() {
        return selectors(value);
    }
    specs
        .iter()
        .all(|spec| names_label(spec.get("nodeSelector")) || names_label(spec.get("affinity")))
}

/// Refuses what the catalog does not offer here and what the engine cannot install yet.
fn check(file: &ComponentFile, target: &Target<'_>) -> Result<(), Refusal> {
    let d = &file.declaration;
    if let Some(distribution) = target.distribution
        && !d.distributions.iter().any(|x| x.as_str() == distribution)
    {
        return Err(Refusal::NotHere {
            component: file.id.clone(),
            place: distribution.to_owned(),
        });
    }
    if !runs_on(&d.architectures, target.architectures) {
        return Err(Refusal::NotHere {
            component: file.id.clone(),
            place: format!(
                "nodes of {}: it runs on {} nodes only",
                target
                    .architectures
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
                d.architectures
                    .iter()
                    .map(|a| a.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    if !crate::kube_version::admits(&d.kube_version, target.kube_version).unwrap_or(false) {
        return Err(Refusal::NotHere {
            component: file.id.clone(),
            place: format!("Kubernetes {}", target.kube_version),
        });
    }
    unsupported(file).map_or(Ok(()), |why| {
        Err(Refusal::Unsupported {
            component: file.id.clone(),
            why,
        })
    })
}

/// The steps that write again what removing `id` takes its values out of.
///
/// Rewrite each managed chart or packaged chart config. Write a packaged chart's prerequisites
/// before a config that still has values.
///
/// # Errors
///
/// A release or contribution does not read, a manifest file is missing, or a packaged chart's
/// major does not match.
pub fn without(
    snapshot: &Snapshot,
    id: &str,
    target: &Target<'_>,
    manifests: &Manifests,
    inputs: Inputs<'_>,
) -> Result<Vec<Step>, Refusal> {
    let Some(file) = snapshot.components.get(id) else {
        return Ok(Vec::new());
    };
    let rest = target
        .written
        .iter()
        .filter(|c| *c != id)
        .cloned()
        .collect();
    let contributions = contributions_of(snapshot, &rest);
    let mut steps: Vec<Step> = Vec::new();
    for c in &file.declaration.contributes {
        let (to, release) = (&c.target.component, &c.target.release);
        if steps
            .iter()
            .any(|s| &s.component == to && &s.release == release)
        {
            continue;
        }
        steps.extend(rewrite(
            snapshot,
            target,
            to,
            release,
            manifests,
            &contributions,
            inputs,
        )?);
    }
    Ok(steps)
}

/// Rewrite a managed chart, or write a packaged chart's config after its prerequisites. Neither
/// write names `spec.values`, the person's layer. A release in `inputs.unmigrated` also gets its
/// kept layer.
fn rewrite(
    snapshot: &Snapshot,
    target: &Target<'_>,
    component: &str,
    release: &str,
    manifests: &Manifests,
    contributions: &Contributions,
    inputs: Inputs<'_>,
) -> Result<Vec<Step>, Refusal> {
    let version = &snapshot.index.catalog.version;
    let Some(file) = snapshot.components.get(component) else {
        return Ok(Vec::new());
    };
    if target.written.contains(component) {
        return rewrite_chart(file, version, release, contributions, inputs);
    }
    let Some(chart) = target.packaged.get(component) else {
        return Ok(Vec::new());
    };
    if chart.config_owned_elsewhere {
        return Ok(Vec::new());
    }
    let added = contributions.to(component, release);
    let values_content = if added.is_empty() {
        String::new()
    } else {
        let r = file
            .declaration
            .release(release)
            .and_then(Release::helm)
            .ok_or_else(|| broken(component)(format!("{release} is not a Helm release")))?;
        let upstream = chart.upstream_version.as_deref();
        let packaged_major = upstream.and_then(semver).map(|(major, ..)| major);
        let catalog_major = semver(&r.version).map(|(major, ..)| major);
        if packaged_major.is_none() || packaged_major != catalog_major {
            return Err(Refusal::PackagedChartVersion {
                component: component.to_owned(),
                packaged: upstream
                    .filter(|v| !v.is_empty())
                    .unwrap_or("unknown")
                    .to_owned(),
                catalog: r.version.clone(),
            });
        }
        let mut values = r.values.clone();
        merge_values(&mut values, added);
        values_content(&values)
            .map_err(broken(component))?
            .unwrap_or_default()
    };
    let mut steps = if values_content.is_empty() {
        Vec::new()
    } else {
        let prerequisites = file
            .declaration
            .releases
            .iter()
            .take_while(|r| r.name() != Some(release))
            .filter(|r| matches!(r, Release::Manifest(_) | Release::Inline(_)));
        let kept = Resolved {
            releases: inline_settings(file, inputs),
            secrets: Vec::new(),
        };
        release_steps(
            file,
            version,
            prerequisites,
            manifests,
            &kept,
            target.namespace_labels,
            |_| Ok(Vec::new()),
        )?
    };
    let mut config = HelmChartConfig {
        metadata: ObjectMeta {
            name: Some(chart.name.clone()),
            namespace: Some(CHART_NAMESPACE.to_owned()),
            ..ObjectMeta::default()
        },
        spec: HelmChartConfigSpec {
            values_content: Some(values_content),
            ..HelmChartConfigSpec::default()
        },
    };
    label_release(&mut config.metadata, component, release);
    config
        .metadata
        .annotations
        .get_or_insert_default()
        .insert(CATALOG_VERSION.to_owned(), version.clone());
    steps.push(Step {
        component: component.to_owned(),
        release: release.to_owned(),
        objects: vec![Desired {
            object: dynamic(&config).map_err(broken(component))?,
            namespace: CHART_NAMESPACE.to_owned(),
            field_manager: FIELD_MANAGER,
        }],
        skip_if_present: Vec::new(),
    });
    Ok(steps)
}

/// The step that writes again the `HelmChart` of `release`, which the engine wrote.
fn rewrite_chart(
    file: &ComponentFile,
    version: &str,
    release: &str,
    contributions: &Contributions,
    inputs: Inputs<'_>,
) -> Result<Vec<Step>, Refusal> {
    let Some(r) = file.declaration.release(release).and_then(Release::helm) else {
        return Ok(Vec::new());
    };
    let mut objects = Vec::new();
    if inputs
        .unmigrated
        .contains(&format!("{}/{release}", file.id))
    {
        let layer = inputs
            .kept
            .get(&file.id)
            .and_then(|s| s.releases.get(release))
            .cloned()
            .unwrap_or_default();
        let mut config = config_of(r, &layer).map_err(broken(&file.id))?;
        mark(&mut config.metadata, file, &r.name, version);
        objects.push(Desired {
            object: config,
            namespace: r.namespace.clone(),
            field_manager: SETTINGS_FIELD_MANAGER,
        });
    }
    let mut object = chart_of(file, r, contributions).map_err(broken(&file.id))?;
    mark(&mut object.metadata, file, &r.name, version);
    objects.push(Desired {
        object,
        namespace: r.namespace.clone(),
        field_manager: FIELD_MANAGER,
    });
    Ok(vec![Step {
        component: file.id.clone(),
        release: release.to_owned(),
        objects,
        skip_if_present: Vec::new(),
    }])
}

pub(crate) fn broken(component: &str) -> impl Fn(String) -> Refusal + Copy {
    move |message| Refusal::Broken {
        component: component.to_owned(),
        message,
    }
}

/// The test catalog: the API files in `tests/api/` with the components of `FILES` only, and
/// short stand-ins for the files of their manifest releases.
#[cfg(test)]
pub(crate) mod fixture {
    use std::collections::BTreeMap;

    use k8s_openapi::jiff::Timestamp;

    use crate::snapshot::{self, Fetched, Snapshot};
    use crate::steps::Manifests;

    const FILES: &[&str] = &[
        "cert-manager",
        "cloudnative-pg",
        "crowdsec",
        "falco",
        "keda",
        "keda-http-add-on",
        "system-upgrade-controller",
        "tailscale-operator",
        "traefik",
        "velero",
        "victoria-logs",
        "victoria-metrics-operator",
    ];

    pub(crate) const SUC: &str =
        "https://github.com/rancher/system-upgrade-controller/releases/download/v0.21.1";

    /// Short stand-ins for the files of the manifest releases of `FILES`.
    pub(crate) fn manifests() -> Manifests {
        let crd = |name: &str| {
            format!(
                "apiVersion: apiextensions.k8s.io/v1\nkind: CustomResourceDefinition\nmetadata:\n  name: {name}\n"
            )
        };
        [
            (
                "https://github.com/kubernetes-sigs/gateway-api/releases/download/v1.6.3/standard-install.yaml".to_owned(),
                format!(
                    "{}  annotations:\n    gateway.networking.k8s.io/bundle-version: v1.6.3\n",
                    crd("httproutes.gateway.networking.k8s.io")
                ),
            ),
            (format!("{SUC}/crd.yaml"), crd("plans.upgrade.cattle.io")),
            (
                format!("{SUC}/system-upgrade-controller.yaml"),
                "apiVersion: v1\nkind: Namespace\nmetadata:\n  name: system-upgrade\n---\n\
                 apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: system-upgrade-controller\n  \
                 namespace: system-upgrade\n"
                    .to_owned(),
            ),
        ]
        .into_iter()
        .map(|(url, text)| (url, text.into()))
        .collect()
    }

    /// The catalog of `tests/api/` with the components of `FILES` only.
    pub(crate) fn snapshot() -> Snapshot {
        let mut index = snapshot::index(&snapshot::fixture::file("catalog.json")).unwrap();
        index.components.retain(|c| FILES.contains(&c.id.as_str()));
        index.templates.clear();
        let fetched = Fetched {
            components: FILES
                .iter()
                .map(|id| {
                    let file = snapshot::fixture::file(&format!("components/{id}.json"));
                    let read = snapshot::component(&index, id, &file).unwrap();
                    ((*id).to_owned(), read)
                })
                .collect(),
            templates: BTreeMap::new(),
        };
        Snapshot::assemble(index, fetched, None, Timestamp::UNIX_EPOCH).unwrap()
    }

    /// The random source of the tests: every byte is `0xAB`.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the shape of the random source that `install` takes"
    )]
    pub(crate) fn fixed_bytes(buffer: &mut [u8]) -> Result<(), String> {
        buffer.fill(0xAB);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "the tests read the values of charts of any shape"
    )]

    use k8s_openapi::Resource as _;
    use k8s_openapi::api::core::v1::Secret;
    use kube_core::DynamicObject;
    use serde_json::json;
    use zeabur_catalog_format::common::Generate;
    use zeabur_catalog_format::component::{self, Contribution, ReleaseRef};

    use super::fixture::{fixed_bytes, manifests, snapshot};
    use super::*;
    use crate::applyset;
    use crate::inputs::{ServiceAddresses, Settings, Values};
    use crate::objects::{COMPONENT, HelmChart, INPUTS, MANAGED_BY, MANAGED_BY_ZEABUR, RELEASE};
    use crate::steps::{removal_steps_of, steps_of};

    static NO_VALUES: Values = BTreeMap::new();

    static NO_RELEASES: BTreeSet<String> = BTreeSet::new();

    static NO_LABELS: BTreeMap<String, String> = BTreeMap::new();

    static NO_STEPS: BTreeMap<String, Vec<Step>> = BTreeMap::new();

    const fn none() -> Inputs<'static> {
        Inputs {
            given: &NO_VALUES,
            kept: &NO_VALUES,
            addresses: None,
            unmigrated: &NO_RELEASES,
        }
    }

    /// [`install`] with no steps of the caller and the tests' random source.
    fn install(
        snapshot: &Snapshot,
        id: &str,
        target: &Target<'_>,
        manifests: &Manifests,
        inputs: Inputs<'_>,
    ) -> Result<Install, Refusal> {
        super::install(
            snapshot,
            id,
            target,
            manifests,
            inputs,
            &NO_STEPS,
            &mut fixed_bytes,
        )
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    fn kind(object: &DynamicObject) -> &str {
        object.types.as_ref().map_or("", |t| t.kind.as_str())
    }

    fn label<'a>(object: &'a DynamicObject, key: &str) -> Option<&'a str> {
        object
            .metadata
            .labels
            .as_ref()?
            .get(key)
            .map(String::as_str)
    }

    fn map(value: Value) -> Map<String, Value> {
        let Value::Object(m) = value else {
            unreachable!()
        };
        m
    }

    /// What a person sets for `component`: the layer of each release and the Secret keys.
    fn settings_of(
        component: &str,
        releases: &[(&str, Value)],
        secrets: &[(&str, &str)],
    ) -> Values {
        Values::from([(
            component.to_owned(),
            Settings {
                releases: releases
                    .iter()
                    .map(|(r, v)| ((*r).to_owned(), map(v.clone())))
                    .collect(),
                secrets: secrets
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            },
        )])
    }

    fn bare<'a>(
        empty: &'a BTreeSet<String>,
        packaged: &'a BTreeMap<String, PackagedChart>,
    ) -> Target<'a> {
        Target {
            distribution: Some("k3s"),
            platform: "linux/amd64",
            architectures: empty,
            kube_version: "v1.36.5+k3s1",
            capabilities: empty,
            components: empty,
            written: empty,
            packaged,
            namespace_labels: &NO_LABELS,
        }
    }

    fn with_inputs(id: &str, given: &Values, kept: &Values) -> Result<Install, Refusal> {
        let (empty, packaged) = (BTreeSet::new(), BTreeMap::new());
        let inputs = Inputs {
            given,
            kept,
            ..none()
        };
        install(
            &snapshot(),
            id,
            &bare(&empty, &packaged),
            &manifests(),
            inputs,
        )
    }

    /// Velero's layer with a store: the catalog's list item with a bucket and an S3 URL, since
    /// Helm replaces a list as a whole.
    fn velero_layer(bucket: &str) -> Value {
        let velero = &snapshot().components["velero"];
        let release = velero
            .declaration
            .release("velero")
            .unwrap()
            .helm()
            .unwrap();
        let mut item = release.values["configuration"]["backupStorageLocation"][0].clone();
        item["bucket"] = json!(bucket);
        item["config"]["s3Url"] = json!("https://minio.minio:9000");
        json!({"configuration": {"backupStorageLocation": [item]}})
    }

    const CLOUD: &str = "velero/velero-credentials/cloud";

    fn velero_given() -> Values {
        settings_of(
            "velero",
            &[("velero", velero_layer("backups"))],
            &[(CLOUD, "[default]\naws_access_key_id=a\n")],
        )
    }

    /// The objects of an install, by `kind/name`.
    fn objects(install: &Install) -> Vec<String> {
        install
            .steps
            .iter()
            .flat_map(|s| &s.objects)
            .map(|d| {
                format!(
                    "{}/{}",
                    kind(&d.object),
                    d.object.metadata.name.clone().unwrap_or_default()
                )
            })
            .collect()
    }

    fn secret(install: &Install, name: &str) -> BTreeMap<String, String> {
        let object = install
            .steps
            .iter()
            .flat_map(|s| &s.objects)
            .find(|d| {
                kind(&d.object) == "Secret" && d.object.metadata.name.as_deref() == Some(name)
            })
            .unwrap();
        let secret: Secret = object.object.clone().try_parse().unwrap();
        secret
            .data
            .unwrap_or_default()
            .into_iter()
            .map(|(k, v)| (k, String::from_utf8(v.0).unwrap()))
            .collect()
    }

    fn desired_of<'a>(install: &'a Install, kind_name: &str) -> Option<&'a Desired> {
        install
            .steps
            .iter()
            .flat_map(|s| &s.objects)
            .find(|d| kind(&d.object) == kind_name)
    }

    fn chart_of(install: &Install) -> HelmChart {
        desired_of(install, HelmChart::KIND)
            .unwrap()
            .object
            .clone()
            .try_parse()
            .unwrap()
    }

    fn chart_values(install: &Install) -> Value {
        serde_saphyr::from_str(chart_of(install).spec.values_content.as_deref().unwrap()).unwrap()
    }

    /// The `spec.values` of the install's `HelmChartConfig`, the person's layer, and its field
    /// manager.
    fn layer_written(install: &Install) -> Option<(Value, &'static str)> {
        let d = desired_of(install, HelmChartConfig::KIND)?;
        let config: HelmChartConfig = d.object.clone().try_parse().ok()?;
        Some((Value::Object(config.spec.values?), d.field_manager))
    }

    fn state(install: &Install, key: &str) -> InputState {
        install
            .secrets
            .iter()
            .find(|s| secret_key(&s.secret) == key)
            .unwrap()
            .state
    }

    fn addresses(cidr: &str, taken: &[&str]) -> ServiceAddresses {
        ServiceAddresses {
            cidrs: vec![cidr.to_owned()],
            taken: taken.iter().map(|a| a.parse().unwrap()).collect(),
        }
    }

    /// Velero with two values that `generate: {type: clusterIP}`, as Zeabur Builder's zot does.
    fn with_cluster_ips(given: &Values, kept: &Values, at: Option<&ServiceAddresses>) -> Install {
        let mut snapshot = snapshot();
        let velero = snapshot.components.get_mut("velero").unwrap();
        let Some(Release::Helm(release)) = velero.declaration.releases.first_mut() else {
            unreachable!()
        };
        for path in ["service.clusterIP", "other.clusterIP"] {
            release.generated.push(component::Generated {
                path: path.to_owned(),
                generate: Generate::ClusterIp,
            });
        }
        let (empty, packaged) = (BTreeSet::new(), BTreeMap::new());
        let inputs = Inputs {
            given,
            kept,
            addresses: at,
            ..none()
        };
        install(
            &snapshot,
            "velero",
            &bare(&empty, &packaged),
            &manifests(),
            inputs,
        )
        .unwrap()
    }

    fn velero_settings(install: &Install) -> &ReleaseSettings {
        install
            .settings
            .iter()
            .find(|r| r.release == "velero")
            .unwrap()
    }

    #[test]
    fn a_generated_cluster_ip_goes_into_the_written_layer_and_not_into_the_chart() {
        let k3s = addresses("10.43.0.0/16", &["10.43.0.1", "10.43.0.10"]);
        let install = with_cluster_ips(&velero_given(), &Values::new(), Some(&k3s));
        let (layer, manager) = layer_written(&install).unwrap();
        assert_eq!(layer["service"]["clusterIP"], "10.43.0.2");
        assert_eq!(layer["other"]["clusterIP"], "10.43.0.3");
        assert_eq!(manager, SETTINGS_FIELD_MANAGER);
        // The catalog's layer does not have it.
        assert!(chart_values(&install).get("service").is_none());

        // Once on the cluster, the address stays, and the plan does not write the layer.
        let held = addresses("10.43.0.0/16", &["10.43.0.1", "10.43.0.2", "10.43.0.10"]);
        let mut kept = velero_layer("backups");
        kept["service"] = json!({"clusterIP": "10.43.0.2"});
        kept["other"] = json!({"clusterIP": "10.43.0.3"});
        let kept = settings_of("velero", &[("velero", kept)], &[(CLOUD, "c")]);
        let again = with_cluster_ips(&Values::new(), &kept, Some(&held));
        assert!(!velero_settings(&again).write);
        assert_eq!(layer_written(&again), None);
    }

    #[test]
    fn the_layer_goes_into_a_helm_chart_config_and_the_secrets_before_the_chart() {
        let install = with_inputs("velero", &velero_given(), &Values::new()).unwrap();
        assert_eq!(install.missing(), None);
        assert_eq!(
            objects(&install),
            [
                "Namespace/velero",
                "Secret/velero-credentials",
                "Secret/velero-ca",
                "Secret/velero-repo-credentials",
                "Secret/velero-backup-key",
                "HelmChartConfig/velero",
                "HelmChart/velero",
            ]
        );
        let (layer, manager) = layer_written(&install).unwrap();
        assert_eq!(manager, SETTINGS_FIELD_MANAGER);
        assert_eq!(layer, velero_layer("backups"));
        // The chart has the catalog's layer only.
        let values = chart_values(&install);
        assert_eq!(
            values["configuration"]["backupStorageLocation"][0].get("bucket"),
            None
        );
        assert_eq!(values["deployNodeAgent"], false);
        let chart = desired_of(&install, HelmChart::KIND).unwrap();
        assert_eq!(chart.field_manager, FIELD_MANAGER);

        assert_eq!(state(&install, CLOUD), InputState::Given);
        assert_eq!(
            secret(&install, "velero-credentials")["cloud"],
            "[default]\naws_access_key_id=a\n"
        );
        // A key that is neither required nor generated is created empty.
        assert_eq!(
            state(&install, "velero/velero-ca/ca.crt"),
            InputState::Empty
        );
        assert_eq!(secret(&install, "velero-ca")["ca.crt"], "");
        let password = &secret(&install, "velero-repo-credentials")["repository-password"];
        assert_eq!(password.len(), 128);
        assert!(password.chars().all(|c| c.is_ascii_hexdigit()));
        let key = &secret(&install, "velero-backup-key")["key"];
        assert_eq!(key.len(), 32);
        assert_eq!(
            state(&install, "velero/velero-backup-key/key"),
            InputState::Generated
        );
    }

    #[test]
    fn an_inline_release_input_patches_its_object_and_is_kept_in_an_annotation() {
        let (capabilities, components) = (BTreeSet::new(), set(&["victoria-metrics-operator"]));
        let (written, packaged) = (BTreeSet::new(), BTreeMap::new());
        let target = Target {
            components: &components,
            capabilities: &capabilities,
            written: &written,
            ..bare(&capabilities, &packaged)
        };
        let plan = |given: &Values, kept: &Values| {
            let inputs = Inputs {
                given,
                kept,
                ..none()
            };
            install(&snapshot(), "victoria-logs", &target, &manifests(), inputs).unwrap()
        };
        let single = |install: &Install| {
            install
                .steps
                .iter()
                .flat_map(|s| &s.objects)
                .find(|d| kind(&d.object) == "VLSingle")
                .map(|d| d.object.clone())
                .unwrap()
        };
        let logs = |layer: Value| settings_of("victoria-logs", &[("logs", layer)], &[]);

        let given = logs(json!({"storageClass": "fast"}));
        let install = plan(&given, &NO_VALUES);
        assert_eq!(install.missing(), None);
        let object = single(&install);
        assert_eq!(object.data["spec"]["storage"]["storageClassName"], "fast");
        let annotations = object.metadata.annotations.unwrap_or_default();
        assert_eq!(annotations[INPUTS], r#"{"storageClass":"fast"}"#);

        // A later install without the input keeps the one given before.
        let install = plan(&NO_VALUES, &given);
        assert_eq!(
            single(&install).data["spec"]["storage"]["storageClassName"],
            "fast"
        );

        let install = plan(&NO_VALUES, &NO_VALUES);
        assert_eq!(
            single(&install).data["spec"]["storage"].get("storageClassName"),
            None
        );

        for wrong in [
            json!({"storageClass": "Fast!"}),
            json!({"storageClas": "fast"}),
        ] {
            let install = plan(&logs(wrong), &NO_VALUES);
            assert!(matches!(
                install.missing(),
                Some(Refusal::Invalid { release, .. }) if release == "logs"
            ));
        }
    }

    #[test]
    fn a_required_key_without_a_value_or_a_layer_that_fails_settings_is_refused() {
        let install = with_inputs("velero", &Values::new(), &Values::new()).unwrap();
        assert_eq!(state(&install, CLOUD), InputState::Missing);
        assert_eq!(
            install.missing(),
            Some(Refusal::Missing {
                component: "velero".to_owned(),
                input: CLOUD.to_owned(),
            })
        );
        // An empty text is no value.
        let given = settings_of("velero", &[], &[(CLOUD, "")]);
        let install = with_inputs("velero", &given, &Values::new()).unwrap();
        assert_eq!(state(&install, CLOUD), InputState::Missing);

        let given = settings_of("velero", &[], &[(CLOUD, "c")]);
        let install = with_inputs("velero", &given, &Values::new()).unwrap();
        let Some(Refusal::Invalid {
            component,
            release,
            problem,
        }) = install.missing()
        else {
            panic!("velero's settings are not refused as invalid");
        };
        assert_eq!((component.as_str(), release.as_str()), ("velero", "velero"));
        assert_eq!(Some(&problem), velero_settings(&install).problems.first());
    }

    #[test]
    fn a_kept_layer_and_kept_keys_are_reused_and_never_generated_again() {
        let kept = settings_of(
            "velero",
            &[("velero", velero_layer("old"))],
            &[
                (CLOUD, "old credentials"),
                (
                    "velero/velero-repo-credentials/repository-password",
                    "kept password",
                ),
            ],
        );
        let install = with_inputs("velero", &Values::new(), &kept).unwrap();
        assert_eq!(install.missing(), None);
        assert_eq!(state(&install, CLOUD), InputState::Kept);
        assert_eq!(
            secret(&install, "velero-repo-credentials")["repository-password"],
            "kept password"
        );
        assert_eq!(velero_settings(&install).layer, map(velero_layer("old")));
        assert_eq!(layer_written(&install), None);

        // A given layer replaces the kept one; a key left out is kept.
        let given = settings_of("velero", &[("velero", velero_layer("new"))], &[]);
        let install = with_inputs("velero", &given, &kept).unwrap();
        assert_eq!(layer_written(&install).unwrap().0, velero_layer("new"));
        assert_eq!(state(&install, CLOUD), InputState::Kept);
    }

    #[test]
    fn keys_that_share_a_secret_are_its_keys() {
        let given = settings_of(
            "tailscale-operator",
            &[],
            &[
                ("tailscale/operator-oauth/client_id", "id"),
                ("tailscale/operator-oauth/client_secret", "secret"),
            ],
        );
        let install = with_inputs("tailscale-operator", &given, &Values::new()).unwrap();
        assert_eq!(
            objects(&install),
            [
                "Namespace/tailscale",
                "Secret/operator-oauth",
                "HelmChart/tailscale-operator",
            ]
        );
        assert_eq!(
            secret(&install, "operator-oauth"),
            BTreeMap::from([
                ("client_id".to_owned(), "id".to_owned()),
                ("client_secret".to_owned(), "secret".to_owned()),
            ])
        );
    }

    #[test]
    fn what_the_engine_cannot_install_yet_says_why() {
        let snapshot = snapshot();
        assert_eq!(unsupported(&snapshot.components["crowdsec"]), None);
        assert_eq!(unsupported(&snapshot.components["traefik"]), None);
        assert_eq!(unsupported(&snapshot.components["velero"]), None);
    }

    fn plan(id: &str, capabilities: &[&str], components: &[&str]) -> Result<Install, Refusal> {
        plan_written(id, capabilities, components, &[])
    }

    fn plan_written(
        id: &str,
        capabilities: &[&str],
        components: &[&str],
        written: &[&str],
    ) -> Result<Install, Refusal> {
        let capabilities = set(capabilities);
        let components = set(components);
        let written = set(written);
        let target = Target {
            distribution: Some("k3s"),
            platform: "linux/amd64",
            architectures: &NO_RELEASES,
            kube_version: "v1.36.5+k3s1",
            capabilities: &capabilities,
            components: &components,
            written: &written,
            packaged: &BTreeMap::new(),
            namespace_labels: &NO_LABELS,
        };
        install(&snapshot(), id, &target, &manifests(), none())
    }

    #[test]
    fn cert_manager_installs_its_chart_then_its_issuers() {
        let install = plan("cert-manager", &["ingress"], &[]).unwrap();
        assert_eq!(install.components, ["cert-manager"]);
        let releases: Vec<&str> = install.steps.iter().map(|s| s.release.as_str()).collect();
        assert_eq!(releases, ["cert-manager", "issuers"]);

        let chart = &install.steps[0].objects;
        let namespace = &chart[0].object;
        assert_eq!(kind(namespace), "Namespace");
        assert_eq!(label(namespace, Level::ENFORCE), Some("restricted"));
        let helm: HelmChart = chart[1].object.clone().try_parse().unwrap();
        assert_eq!(kind(&chart[1].object), HelmChart::KIND);
        assert_eq!(helm.metadata.namespace.as_deref(), Some(CHART_NAMESPACE));
        assert_eq!(
            helm.spec.chart,
            "oci://quay.io/jetstack/charts/cert-manager"
        );
        assert_eq!(helm.spec.version.as_deref(), Some("v1.21.3"));
        assert_eq!(helm.spec.target_namespace.as_deref(), Some("cert-manager"));
        assert_eq!(
            helm.spec.failure_policy,
            Some(crate::objects::FailurePolicy::Abort)
        );
        assert_eq!(label(&chart[1].object, COMPONENT), Some("cert-manager"));
        assert_eq!(label(&chart[1].object, MANAGED_BY), Some(MANAGED_BY_ZEABUR));
        assert_eq!(
            helm.metadata.annotations.unwrap_or_default()[CATALOG_VERSION],
            snapshot().index.catalog.version
        );

        // The release's values are the chart's values.
        let values: Value =
            serde_saphyr::from_str(helm.spec.values_content.as_deref().unwrap()).unwrap();
        assert_eq!(values["crds"]["keep"], true);
        assert_eq!(values["resources"]["limits"]["memory"], "128Mi");
        assert_eq!(values["webhook"]["resources"]["limits"]["memory"], "64Mi");
        assert!(
            values["webhook"]["image"]["tag"]
                .as_str()
                .unwrap()
                .contains("@sha256:")
        );

        // The issuers' namespace is already written by the step before.
        let issuers: Vec<&str> = install.steps[1]
            .objects
            .iter()
            .map(|d| d.object.metadata.name.as_deref().unwrap())
            .collect();
        // An inline release is an ApplySet: its parent Secret first, then its members.
        assert_eq!(
            issuers,
            [
                "applyset-cert-manager-issuers",
                "letsencrypt-staging",
                "letsencrypt"
            ]
        );
        let parent = &install.steps[1].objects[0].object;
        assert_eq!(kind(parent), "Secret");
        assert_eq!(parent.metadata.namespace.as_deref(), Some("cert-manager"));
        let id = applyset::id("applyset-cert-manager-issuers", "cert-manager");
        assert_eq!(label(parent, applyset::ID), Some(id.as_str()));
        assert_eq!(
            parent.metadata.annotations.as_ref().unwrap()[applyset::GROUP_KINDS],
            "ClusterIssuer.cert-manager.io"
        );
        let issuer = &install.steps[1].objects[1].object;
        assert_eq!(label(issuer, RELEASE), Some("issuers"));
        assert_eq!(label(issuer, applyset::PART_OF), Some(id.as_str()));
    }

    #[test]
    fn a_needed_capability_the_cluster_lacks_comes_first() {
        let install = plan("cert-manager", &[], &[]).unwrap();
        assert_eq!(install.components, ["traefik", "cert-manager"]);

        let install = plan("cloudnative-pg", &["ingress"], &[]).unwrap();
        assert_eq!(install.components, ["cert-manager", "cloudnative-pg"]);
    }

    #[test]
    fn a_needed_component_comes_first_unless_installed() {
        let install = plan("keda-http-add-on", &[], &[]).unwrap();
        assert_eq!(install.components, ["keda", "keda-http-add-on"]);
        let install = plan("keda-http-add-on", &[], &["keda"]).unwrap();
        assert_eq!(install.components, ["keda-http-add-on"]);
    }

    #[test]
    fn a_needed_component_the_engine_began_stays_in_the_plan_once_detected() {
        // cert-manager's chart is written and its CRDs make it detected, but its issuers are not
        // written yet.
        let install = plan_written(
            "cloudnative-pg",
            &["ingress", "certificates"],
            &["cert-manager"],
            &["cert-manager"],
        )
        .unwrap();
        assert_eq!(install.components, ["cert-manager", "cloudnative-pg"]);
        let install = plan_written("keda-http-add-on", &[], &["keda"], &["keda"]).unwrap();
        assert_eq!(install.components, ["keda", "keda-http-add-on"]);
    }

    #[test]
    fn an_unknown_component_is_refused() {
        assert!(matches!(
            plan("nothing", &[], &[]),
            Err(Refusal::Unknown(_))
        ));
    }

    #[test]
    fn a_distribution_the_component_does_not_list_is_refused() {
        let capabilities = set(&["ingress"]);
        let components = set(&[]);
        let target = Target {
            distribution: Some("minikube"),
            platform: "linux/amd64",
            architectures: &NO_RELEASES,
            kube_version: "v1.36.5+k3s1",
            capabilities: &capabilities,
            components: &components,
            written: &BTreeSet::new(),
            packaged: &BTreeMap::new(),
            namespace_labels: &NO_LABELS,
        };
        let refusal =
            install(&snapshot(), "cert-manager", &target, &manifests(), none()).unwrap_err();
        assert!(matches!(refusal, Refusal::NotHere { place, .. } if place == "minikube"));
    }

    #[test]
    fn a_kubernetes_version_outside_the_components_range_is_refused() {
        let capabilities = set(&["ingress"]);
        let components = set(&[]);
        let target = Target {
            distribution: Some("k3s"),
            platform: "linux/amd64",
            architectures: &NO_RELEASES,
            kube_version: "v1.33.4+k3s1",
            capabilities: &capabilities,
            components: &components,
            written: &BTreeSet::new(),
            packaged: &BTreeMap::new(),
            namespace_labels: &NO_LABELS,
        };
        let refusal =
            install(&snapshot(), "victoria-logs", &target, &manifests(), none()).unwrap_err();
        assert!(
            matches!(refusal, Refusal::NotHere { component, place } if component == "victoria-logs" && place == "Kubernetes v1.33.4+k3s1")
        );
        assert!(install(&snapshot(), "cert-manager", &target, &manifests(), none()).is_ok());
    }

    #[test]
    fn a_manifest_release_writes_the_objects_of_its_files() {
        let install = plan("system-upgrade-controller", &[], &[]).unwrap();
        let steps: Vec<(&str, Vec<&str>)> = install
            .steps
            .iter()
            .map(|s| {
                (
                    s.release.as_str(),
                    s.objects.iter().map(|d| kind(&d.object)).collect(),
                )
            })
            .collect();
        // The controller file's own Namespace is left out: the first step writes it with the
        // component's Pod Security level.
        assert_eq!(
            steps,
            [
                (
                    "crds",
                    vec!["Namespace", "Secret", "CustomResourceDefinition"]
                ),
                ("controller", vec!["Secret", "Deployment"]),
            ]
        );
        let namespace = &install.steps[0].objects[0].object;
        assert_eq!(label(namespace, Level::ENFORCE), Some("privileged"));
        // A release of CRDs alone keeps its parent with no members: a CRD is never pruned.
        let crds = &install.steps[0].objects;
        assert!(
            crds.iter()
                .all(|d| label(&d.object, applyset::PART_OF).is_none())
        );
        let parent = crds[1].object.metadata.annotations.as_ref().unwrap();
        assert_eq!(parent[applyset::GROUP_KINDS], "");
        let deployment = &install.steps[1].objects[1];
        assert!(label(&deployment.object, applyset::PART_OF).is_some());
        assert_eq!(label(&deployment.object, RELEASE), Some("controller"));
        assert_eq!(
            label(&deployment.object, COMPONENT),
            Some("system-upgrade-controller")
        );

        let traefik = plan("traefik", &[], &[]).unwrap();
        assert_eq!(
            traefik.steps[0].skip_if_present,
            ["httproutes.gateway.networking.k8s.io"]
        );
    }

    #[test]
    fn an_inline_only_component_writes_its_objects() {
        let install = plan(
            "victoria-logs",
            &["certificates"],
            &["victoria-metrics-operator"],
        )
        .unwrap();
        assert_eq!(install.components, ["victoria-logs"]);
        let kinds: Vec<&str> = install.steps[0]
            .objects
            .iter()
            .map(|d| kind(&d.object))
            .collect();
        assert_eq!(kinds[0], "Namespace");
        assert!(kinds[1..].iter().all(|k| *k != HelmChart::KIND));
    }

    #[test]
    fn the_callers_steps_and_namespace_labels_go_into_the_install_and_the_removal() {
        let labels = BTreeMap::from([("example.com/platform".to_owned(), "true".to_owned())]);
        let own = Step {
            component: "velero".to_owned(),
            release: "own".to_owned(),
            objects: Vec::new(),
            skip_if_present: Vec::new(),
        };
        let extra = BTreeMap::from([("velero".to_owned(), vec![own.clone()])]);
        let (empty, packaged) = (BTreeSet::new(), BTreeMap::new());
        let target = Target {
            namespace_labels: &labels,
            ..bare(&empty, &packaged)
        };
        let inputs = Inputs {
            given: &velero_given(),
            ..none()
        };
        let snapshot = snapshot();
        let install = super::install(
            &snapshot,
            "velero",
            &target,
            &manifests(),
            inputs,
            &extra,
            &mut fixed_bytes,
        )
        .unwrap();
        assert_eq!(install.steps.last(), Some(&own));
        let namespace = &install.steps[0].objects[0].object;
        assert_eq!(kind(namespace), "Namespace");
        assert_eq!(label(namespace, "example.com/platform"), Some("true"));
        assert_eq!(label(namespace, Level::ENFORCE), Some("restricted"));

        let velero = &snapshot.components["velero"];
        let removal = removal_steps_of(
            velero,
            &snapshot.index.catalog.version,
            &Manifests::new(),
            &labels,
            std::slice::from_ref(&own),
        )
        .unwrap();
        assert_eq!(removal.last(), Some(&own));
        let namespace = &removal[0].objects[0].object;
        assert_eq!(label(namespace, "example.com/platform"), Some("true"));
    }

    /// The test snapshot where `from` adds `values` to keda's release.
    fn contributing(snapshot: &mut Snapshot, from: &str, values: &str) {
        let file = snapshot.components.get_mut(from).unwrap();
        file.declaration.contributes.push(Contribution {
            target: ReleaseRef {
                component: "keda".to_owned(),
                release: "keda".to_owned(),
            },
            values: serde_saphyr::from_str(values).unwrap(),
        });
    }

    struct Cluster {
        components: BTreeSet<String>,
        written: BTreeSet<String>,
        packaged: BTreeMap<String, PackagedChart>,
        capabilities: BTreeSet<String>,
    }

    impl Cluster {
        fn new(components: &[&str], written: &[&str]) -> Self {
            Self {
                components: set(components),
                written: set(written),
                packaged: BTreeMap::new(),
                capabilities: set(&["ingress", "certificates"]),
            }
        }

        fn target(&self) -> Target<'_> {
            Target {
                distribution: Some("k3s"),
                platform: "linux/amd64",
                architectures: &NO_RELEASES,
                kube_version: "v1.36.5+k3s1",
                capabilities: &self.capabilities,
                components: &self.components,
                written: &self.written,
                packaged: &self.packaged,
                namespace_labels: &NO_LABELS,
            }
        }
    }

    /// The values of the step's `HelmChart` or packaged chart's `HelmChartConfig`.
    fn values_of(step: &Step) -> Value {
        let content = step
            .objects
            .iter()
            .find_map(|d| d.object.data["spec"]["valuesContent"].as_str())
            .unwrap_or("{}");
        serde_saphyr::from_str(content).unwrap()
    }

    #[test]
    fn a_contributor_without_a_helm_chart_is_refused() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "system-upgrade-controller", "a: 1");
        let cluster = Cluster::new(&[], &[]);
        let refusal = install(
            &snapshot,
            "system-upgrade-controller",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap_err();
        assert_eq!(
            refusal,
            Refusal::Unsupported {
                component: "system-upgrade-controller".to_owned(),
                why: Unsupported::ContributesWithoutChart,
            }
        );
    }

    #[test]
    fn contributions_merge_over_the_release_values_in_id_order() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "keda-http-add-on", "a: http\nonly: http");
        contributing(&mut snapshot, "cloudnative-pg", "a: cnpg");
        let cluster = Cluster::new(&[], &["keda-http-add-on", "cloudnative-pg"]);
        let install = install(&snapshot, "keda", &cluster.target(), &manifests(), none()).unwrap();
        let values = values_of(&install.steps[0]);
        // keda-http-add-on comes after cloudnative-pg by id, so its value wins.
        assert_eq!(values["a"], "http");
        assert_eq!(values["only"], "http");
        let own = values_of(
            &steps_of(
                &snapshot.components["keda"],
                &snapshot.index.catalog.version,
                &manifests(),
                &Resolved::default(),
                &Contributions::default(),
                &NO_LABELS,
                &[],
            )
            .unwrap()[0],
        );
        for (key, value) in own.as_object().unwrap() {
            assert_eq!(&values[key], value, "{key}");
        }
    }

    #[test]
    fn a_rewrite_never_names_the_persons_layer_but_writes_an_unmigrated_one_first() {
        let mut snapshot = snapshot();
        snapshot
            .components
            .get_mut("keda")
            .unwrap()
            .declaration
            .contributes
            .push(Contribution {
                target: ReleaseRef {
                    component: "velero".to_owned(),
                    release: "velero".to_owned(),
                },
                values: map(json!({"added": "keda"})),
            });
        let cluster = Cluster::new(&["velero"], &["velero"]);
        let kept = settings_of(
            "velero",
            &[("velero", velero_layer("old"))],
            &[(CLOUD, "old credentials")],
        );
        let inputs = Inputs {
            kept: &kept,
            ..none()
        };
        let install = install(&snapshot, "keda", &cluster.target(), &manifests(), inputs).unwrap();
        let velero = install.steps.last().unwrap();
        assert_eq!(velero.component, "velero");
        let kinds = |step: &Step| {
            step.objects
                .iter()
                .map(|d| (kind(&d.object).to_owned(), d.field_manager))
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(velero), [("HelmChart".to_owned(), FIELD_MANAGER)]);
        let values = values_of(velero);
        assert_eq!(values["added"], "keda");
        assert_eq!(
            values["configuration"]["backupStorageLocation"][0].get("bucket"),
            None
        );
        assert!(install.settings.iter().all(|r| r.component != "velero"));

        // An unmigrated release gets its kept layer before the chart.
        let unmigrated = set(&["velero/velero"]);
        let inputs = Inputs {
            kept: &kept,
            unmigrated: &unmigrated,
            ..none()
        };
        let install =
            self::install(&snapshot, "keda", &cluster.target(), &manifests(), inputs).unwrap();
        let velero = install.steps.last().unwrap();
        assert_eq!(
            kinds(velero),
            [
                ("HelmChartConfig".to_owned(), SETTINGS_FIELD_MANAGER),
                ("HelmChart".to_owned(), FIELD_MANAGER)
            ]
        );
        assert_eq!(
            velero.objects[0].object.data["spec"]["values"],
            velero_layer("old")
        );
    }

    #[test]
    fn a_target_installed_with_its_contributor_gets_the_values_after_the_contributor() {
        let install = plan("crowdsec", &["certificates"], &[]).unwrap();
        let steps: Vec<(&str, &str)> = install
            .steps
            .iter()
            .map(|s| (s.component.as_str(), s.release.as_str()))
            .collect();
        let traefik = |s: &Step| s.component == "traefik";
        let first = install.steps.iter().position(traefik).unwrap();
        let last = install.steps.iter().rposition(traefik).unwrap();
        let middleware = install
            .steps
            .iter()
            .position(|s| s.release == "bouncer-middleware")
            .unwrap();
        // Traefik does not use the bouncer before CrowdSec's middleware is there.
        assert!(first < middleware && middleware < last, "{steps:?}");
        assert!(
            values_of(&install.steps[first])["experimental"]["plugins"]
                .get("crowdsec-bouncer")
                .is_none()
        );
        assert!(
            values_of(&install.steps[last])["experimental"]["plugins"]["crowdsec-bouncer"]
                .is_object()
        );
    }

    #[test]
    fn installing_a_contributor_writes_the_chart_the_engine_installed_again() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "keda-http-add-on", "a: http");
        let cluster = Cluster::new(&["keda"], &["keda"]);
        let install = install(
            &snapshot,
            "keda-http-add-on",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        let steps: Vec<(&str, &str)> = install
            .steps
            .iter()
            .map(|s| (s.component.as_str(), s.release.as_str()))
            .collect();
        // keda-http-add-on needs keda, so keda comes first without the value, and is written
        // again with it once the add-on's objects are there.
        assert_eq!(
            steps,
            [
                ("keda", "keda"),
                ("keda-http-add-on", "http-add-on"),
                ("keda", "keda")
            ]
        );
        assert!(values_of(&install.steps[0]).get("a").is_none());
        assert_eq!(values_of(&install.steps[2])["a"], "http");

        // cloudnative-pg does not need keda: its own steps, then keda's chart again.
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        let install = self::install(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        let last = install.steps.last().unwrap();
        assert_eq!(
            (last.component.as_str(), last.release.as_str()),
            ("keda", "keda")
        );
        assert_eq!(last.objects.len(), 1);
        assert_eq!(kind(&last.objects[0].object), HelmChart::KIND);
        assert_eq!(values_of(last)["b"], "cnpg");
    }

    #[test]
    fn a_packaged_target_of_the_same_major_gets_merged_values() {
        let mut snapshot = snapshot();
        contributing(
            &mut snapshot,
            "cloudnative-pg",
            "resources: {operator: {requests: {cpu: 30m}}}",
        );
        let mut cluster = Cluster::new(&["keda"], &[]);
        cluster.packaged.insert(
            "keda".to_owned(),
            PackagedChart::new("rke2-keda".to_owned(), Some("100.21.101+up2.21.1")),
        );
        let install = install(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        let last = install.steps.last().unwrap();
        let config: HelmChartConfig = last.objects[0].object.clone().try_parse().unwrap();
        assert_eq!(config.metadata.name.as_deref(), Some("rke2-keda"));
        assert_eq!(config.metadata.namespace.as_deref(), Some(CHART_NAMESPACE));
        assert_eq!(label(&last.objects[0].object, COMPONENT), Some("keda"));
        assert_eq!(
            label(&last.objects[0].object, MANAGED_BY),
            Some(MANAGED_BY_ZEABUR)
        );
        let values = values_of(last);
        assert_eq!(
            values["image"]["keda"]["repository"],
            "ghcr.io/kedacore/keda"
        );
        let requests = &values["resources"]["operator"]["requests"];
        assert_eq!(requests["memory"], "64Mi");
        assert_eq!(requests["cpu"], "30m");
        // The engine's write never names the person's layer.
        assert_eq!(config.spec.values, None);
        assert_eq!(last.objects[0].field_manager, FIELD_MANAGER);
    }

    #[test]
    fn a_packaged_target_gets_its_prerequisites_before_its_config() {
        let mut snapshot = snapshot();
        snapshot
            .components
            .get_mut("cert-manager")
            .unwrap()
            .declaration
            .contributes
            .push(Contribution {
                target: ReleaseRef {
                    component: "traefik".to_owned(),
                    release: "traefik".to_owned(),
                },
                values: serde_saphyr::from_str("accessLog: {enabled: true}").unwrap(),
            });
        let mut cluster = Cluster::new(&["traefik", "cert-manager"], &["cert-manager"]);
        cluster.packaged.insert(
            "traefik".to_owned(),
            PackagedChart::new("traefik".to_owned(), Some("42.4.1")),
        );
        let install = install(
            &snapshot,
            "cert-manager",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        let steps: Vec<_> = install
            .steps
            .iter()
            .filter(|s| s.component == "traefik")
            .collect();
        let [prerequisite, config] = steps.as_slice() else {
            panic!("expected Traefik's prerequisite and config");
        };
        assert_eq!(prerequisite.release, "gateway-api-crds");
        assert_eq!(
            prerequisite.skip_if_present,
            ["httproutes.gateway.networking.k8s.io"]
        );
        // The CRD release keeps an ApplySet parent with no members.
        assert_eq!(kind(&prerequisite.objects[0].object), "Secret");
        let crd = &prerequisite.objects[1].object;
        assert_eq!(kind(crd), "CustomResourceDefinition");
        assert_eq!(label(crd, COMPONENT), Some("traefik"));
        assert_eq!(kind(&config.objects[0].object), HelmChartConfig::KIND);
        assert_eq!(values_of(config)["gatewayClass"]["enabled"], true);

        let steps = without(
            &snapshot,
            "cert-manager",
            &cluster.target(),
            &Manifests::new(),
            none(),
        )
        .unwrap();
        let [config] = steps.as_slice() else {
            panic!("expected only Traefik's empty config");
        };
        let config: HelmChartConfig = config.objects[0].object.clone().try_parse().unwrap();
        assert_eq!(config.spec.values_content.as_deref(), Some(""));
    }

    #[test]
    fn a_packaged_target_with_a_different_or_unknown_major_refuses_contributions() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        let mut cluster = Cluster::new(&["keda"], &[]);
        for (version, expected) in [
            (Some("2.20.101+up1.20.1"), "1.20.1"),
            (Some("invalid"), "invalid"),
            (None, "unknown"),
        ] {
            cluster.packaged.insert(
                "keda".to_owned(),
                PackagedChart::new("rke2-keda".to_owned(), version),
            );
            let refusal = install(
                &snapshot,
                "cloudnative-pg",
                &cluster.target(),
                &manifests(),
                none(),
            )
            .unwrap_err();
            assert!(
                matches!(&refusal, Refusal::PackagedChartVersion { component, packaged, catalog }
                    if component == "keda" && packaged == expected && catalog == "2.21.1"),
                "{refusal}"
            );
        }
    }

    #[test]
    fn removing_the_last_contributor_clears_a_packaged_targets_values() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        let mut cluster = Cluster::new(&["keda", "cloudnative-pg"], &["cloudnative-pg"]);
        cluster.packaged.insert(
            "keda".to_owned(),
            PackagedChart::new("rke2-keda".to_owned(), None),
        );
        let without = without(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &Manifests::new(),
            none(),
        )
        .unwrap();
        let config: HelmChartConfig = without[0].objects[0].object.clone().try_parse().unwrap();
        // An empty config stays, so the removal waits for the chart without the values.
        assert_eq!(config.spec.values_content.as_deref(), Some(""));
    }

    #[test]
    fn a_contribution_to_a_component_not_installed_waits() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        let cluster = Cluster::new(&[], &[]);
        let install = install(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        assert!(install.steps.iter().all(|s| s.component != "keda"));
        assert!(
            install
                .warnings
                .iter()
                .all(|w| !matches!(w, Warning::Unchanged { .. }))
        );

        // Installing keda later picks it up.
        let cluster = Cluster::new(&["cloudnative-pg"], &["cloudnative-pg"]);
        let install =
            self::install(&snapshot, "keda", &cluster.target(), &manifests(), none()).unwrap();
        assert_eq!(values_of(&install.steps[0])["b"], "cnpg");
    }

    #[test]
    fn a_target_another_tool_installed_is_left_with_a_warning() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        let cluster = Cluster::new(&["keda"], &[]);
        let install = install(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        assert!(install.steps.iter().all(|s| s.component != "keda"));
        assert!(install.warnings.contains(&Warning::Unchanged {
            component: "keda".to_owned(),
            values: "b: cnpg\n".to_owned(),
        }));
    }

    #[test]
    fn removing_a_contributor_writes_its_target_without_it() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        contributing(&mut snapshot, "keda-http-add-on", "a: http");
        let cluster = Cluster::new(
            &["keda", "keda-http-add-on", "cloudnative-pg"],
            &["keda", "keda-http-add-on", "cloudnative-pg"],
        );
        let steps = without(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &Manifests::new(),
            none(),
        )
        .unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(kind(&steps[0].objects[0].object), HelmChart::KIND);
        let values = values_of(&steps[0]);
        assert_eq!(values["a"], "http");
        assert!(values.get("b").is_none());
    }

    /// Installs cert-manager, listed for amd64 only, on nodes of `nodes`.
    fn on_nodes(nodes: &[&str]) -> Result<Install, Refusal> {
        let mut snapshot = snapshot();
        if let Some(file) = snapshot.components.get_mut("cert-manager") {
            file.declaration.architectures = vec![Architecture::Amd64];
        }
        let (empty, packaged) = (BTreeSet::new(), BTreeMap::new());
        let nodes: BTreeSet<String> = nodes.iter().map(|&n| n.to_owned()).collect();
        let target = Target {
            architectures: &nodes,
            ..bare(&empty, &packaged)
        };
        install(&snapshot, "cert-manager", &target, &manifests(), none())
    }

    #[test]
    fn a_component_for_other_architectures_is_refused_and_for_some_is_a_warning() {
        let refused = on_nodes(&["arm64"]).unwrap_err();
        assert!(
            matches!(&refused, Refusal::NotHere { place, .. } if place == "nodes of arm64: it runs on amd64 nodes only"),
            "{refused:?}"
        );
        let install = on_nodes(&["amd64", "arm64"]).unwrap();
        assert!(install.warnings.contains(&Warning::SomeNodes {
            component: "cert-manager".to_owned(),
            others: vec!["arm64".to_owned()],
            selected: false,
        }));
        let install = on_nodes(&["amd64"]).unwrap();
        assert!(
            !install
                .warnings
                .iter()
                .any(|w| matches!(w, Warning::SomeNodes { .. })),
            "{:?}",
            install.warnings
        );
    }

    #[test]
    fn values_select_an_architecture_when_every_pod_spec_names_the_label() {
        let selector = json!({"kubernetes.io/arch": "amd64"});
        assert!(selects_architecture(&json!({"nodeSelector": selector})));
        assert!(selects_architecture(
            &json!({"webhook": {"nodeSelector": selector}})
        ));
        assert!(!selects_architecture(
            &json!({"nodeSelector": {"kubernetes.io/os": "linux"}})
        ));
        // A label that only starts with it is another label.
        assert!(!selects_architecture(
            &json!({"nodeSelector": {"kubernetes.io/archive": "amd64"}})
        ));
        let pod = |spec: Value| json!({"spec": {"template": {"spec": spec}}});
        let affinity = json!({"nodeAffinity": {"requiredDuringSchedulingIgnoredDuringExecution":
            {"nodeSelectorTerms": [{"matchExpressions": [{"key": "kubernetes.io/arch",
                "operator": "In", "values": ["amd64"]}]}]}}});
        assert!(selects_architecture(&pod(
            json!({"containers": [], "nodeSelector": selector})
        )));
        assert!(selects_architecture(&pod(
            json!({"containers": [], "affinity": affinity})
        )));
        let both = json!([
            pod(json!({"containers": [], "nodeSelector": selector})),
            pod(json!({"containers": []})),
        ]);
        assert!(!selects_architecture(&both));
        assert_eq!(
            other_architectures(
                ["amd64"],
                &BTreeSet::from(["amd64".to_owned(), "arm64".to_owned()])
            ),
            ["arm64"]
        );
        assert_eq!(
            other_architectures([], &BTreeSet::from(["arm64".to_owned()])),
            Vec::<String>::new()
        );
    }
}
