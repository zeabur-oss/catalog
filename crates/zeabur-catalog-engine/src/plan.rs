//! The plan of an install or a removal of one component on one cluster.
//!
//! The plan has each step's writes and how far the step has come, and each component's health
//! checks. It reads the cluster through [`Cluster`] and the [`Facts`] of [`crate::facts::facts`],
//! and writes nothing but the dry runs that ask kube-apiserver for its warnings.
//!
//! An install is the steps of [`install::install`]. A release often needs the one before it
//! (cert-manager's `ClusterIssuers` need its CRDs), so the caller writes one step at a time, the
//! first step that is not ready, with [`crate::apply::apply_next`], and plans again until every
//! step and health check is ready.
//! A component's health checks run once its steps are ready, and the next component's steps wait
//! for them: a chart can need the webhook of an operator installed before it. While they wait,
//! the plan is [`Plan::held`]. Steps of the same component do not wait for its checks. A release
//! with `skipIfPresent` is left out when every CRD it lists exists and the engine did not write
//! it. A release with `kubeVersion` is left out on the Kubernetes versions outside that range.
//!
//! A component that adds values to another's release writes that release again, as
//! [`install`] describes. The engine never changes a `HelmChartConfig` it did not write: the
//! plan warns, with the values to add, and leaves it as it is.
//!
//! A removal first writes again the releases the component added values to, then deletes, in
//! reverse order, the objects the engine wrote, except namespaces, CRDs, volumes and claims:
//! deleting a `HelmChart` makes helm-controller uninstall its release, and what the catalog lists
//! as `leftovers` stays. Deleting a CRD deletes every object of its kind, including ones a person
//! or another component made, so the CRDs the engine wrote are added to the leftovers, along with
//! the namespaces the plan keeps. The engine refuses removal while an installed component needs
//! this one, while objects of its custom resources exist outside its namespaces, or while volumes
//! use its CSI drivers [installers].
//!
//! The person's layer of a chart release goes into the `spec.values` of the release's
//! `HelmChartConfig`, which helm-controller merges over the `HelmChart`'s values
//! [helm-controller]. The plan writes the layer as [`Op::ApplySettings`]: as
//! [`SETTINGS_FIELD_MANAGER`]. The caller decides whether the settings write may take
//! ownership of fields from another manager. Every [`Op::Apply`] write uses
//! [`crate::objects::FIELD_MANAGER`], sends no `spec.values` and leaves existing field
//! ownership in place [ssa]. It is forced only at the places of [`Request::take_over`]: the
//! caller finds the fields another manager owns and decides to take them over. The engine never
//! forces another write. A later plan reads the layer and the Secret keys back, so an
//! upgrade keeps them. A removal deletes the layer's `HelmChartConfig` and leaves the Secrets.
//!
//! The engine makes no rights decision and no HTTP request: the caller checks who may install,
//! downloads the files of [`World::downloads`] and passes them in.
//!
//! [installers]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/installers.mdx
//! [helm-controller]: https://github.com/k3s-io/helm-controller/blob/v0.16.27/pkg/apis/helm.cattle.io/v1/types.go
//! [ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management

#![expect(
    clippy::disallowed_types,
    reason = "the person's layer and Helm values of any chart's shape"
)]

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::{Namespace, PersistentVolume, PersistentVolumeClaim, Secret};
use k8s_openapi::api::networking::v1::{IPAddress, ServiceCIDR};
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use k8s_openapi::{ByteString, Resource as _};
use kube_core::params::Preconditions;
use kube_core::{ApiResource, DynamicObject};
use serde_json::{Map, Value, json};
use zeabur_catalog_format::common::{Distribution, Generate};
use zeabur_catalog_format::component::{Health, LabelSelector, Release, SelectorOperator};

use crate::cluster::{Cluster, ClusterError};
use crate::detect::{detect, distribution};
use crate::facts::{Facts, failed};
use crate::inputs::{Inputs, ServiceAddresses, Settings, Values, held, input_secrets, secret_key};
use crate::install::{self, Install, PackagedChart, Refusal, Target, Warning};
use crate::installed::{InstallSource, semver, written};
use crate::kube_version;
use crate::objects::{
    CHART_NAMESPACE, COMPONENT, FIELD_MANAGER, HelmChart, HelmChartConfig, INPUTS, MANAGED_BY,
    MANAGED_BY_ZEABUR, RELEASE, SETTINGS_FIELD_MANAGER, ServedResource,
};
use crate::pod_security::Level;
use crate::progress::{
    Awaited, Progress, chart_progress, check_progress, component_object_progress, config_progress,
    health_resource, timeout_seconds,
};
use crate::readiness::Reason;
use crate::snapshot::{ComponentFile, Snapshot, needed_by};
use crate::steps::{
    Desired, Download, Manifests, POD_SECURITY_MODES, Step, downloads, input_holders,
    removal_steps_of, set_failure_policy,
};

mod holds;
#[cfg(test)]
mod tests;

pub use holds::{HoldsError, holds, lacks};

/// Install or remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Install the component and the ones it needs.
    Install,
    /// Remove the component.
    Remove,
}

/// The values the caller moves into the person's layer of a chart release.
///
/// They come from where an earlier version of the caller kept them. It gets the component's file,
/// the release's name, the metadata of the `HelmChart` the engine wrote for the release and the
/// kept layer, and answers the new layer, or `None` when it moves nothing.
pub type Moved = dyn Fn(&ComponentFile, &str, &ObjectMeta, &Map<String, Value>) -> Option<Map<String, Value>>
    + Sync;

/// What a plan is made against: one catalog release, the facts of one cluster, and the caller's
/// own parts.
pub struct World<'a> {
    snapshot: &'a Snapshot,
    facts: &'a Facts,
    namespace_labels: &'a BTreeMap<String, String>,
    extra: &'a BTreeMap<String, Vec<Step>>,
    moved: &'a Moved,
    now: Timestamp,
    health: bool,
    acme_registration: bool,
    distribution: Option<Distribution>,
    /// The capabilities a running component gives.
    capabilities: BTreeSet<String>,
    /// The components found by more than CRDs a removal left.
    running: BTreeSet<String>,
    /// How each installed component was installed.
    sources: BTreeMap<String, InstallSource>,
    /// The components the engine wrote.
    written: BTreeSet<String>,
    /// The components the distribution packages, with their `HelmChart` in `kube-system`.
    packaged: BTreeMap<String, PackagedChart>,
}

impl std::fmt::Debug for World<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("World")
            .field("catalog", &self.snapshot.index.catalog.version)
            .field("now", &self.now)
            .field("running", &self.running)
            .field("written", &self.written)
            .finish_non_exhaustive()
    }
}

/// One install or removal to plan.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// Install or remove.
    pub action: Action,
    /// The component's id.
    pub component: &'a str,
    /// The values the person gives, over the kept ones; an install reads them.
    pub given: &'a Values,
    /// The files of [`World::downloads`], checked with [`crate::steps::verify`].
    pub manifests: &'a Manifests,
    /// The places whose fields the caller takes over from other managers: their
    /// [`Op::Apply`] is forced. Empty forces nothing.
    pub take_over: &'a [Place],
}

/// The plan of an install or a removal.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Install or remove.
    pub action: Action,
    /// The components it installs, in order, or the one it removes.
    pub components: Vec<String>,
    /// The steps, in order.
    pub steps: Vec<StepPlan>,
    /// The health checks of the components it installs.
    pub checks: Vec<Check>,
    /// What to know before installing.
    pub warnings: Vec<Warning>,
    /// The person's layer of each chart release of the components it installs.
    pub settings: Vec<crate::inputs::ReleaseSettings>,
    /// The Secret keys of the components it installs, with their values.
    pub secrets: Vec<crate::inputs::SecretValue>,
    /// What a removal leaves, as the catalog lists it (`customresourcedefinitions`,
    /// `secrets/<name>`), with the Secrets of the component's keys as `namespace/name` and each
    /// retained CRD, volume or claim as `resource/name`.
    pub leftovers: Vec<String>,
    /// Every step and check is ready.
    pub done: bool,
    /// The next step waits for the health checks of a component before it, so the caller writes
    /// nothing yet.
    pub held: bool,
    /// The first required Secret key without a value, or release whose values fail its
    /// `inputs`: the caller writes nothing while there is one.
    pub missing: Option<Refusal>,
    /// The engine wrote an object of a step of the plan.
    pub ours: bool,
}

/// One step of a plan.
#[derive(Debug, Clone, PartialEq)]
pub struct StepPlan {
    /// The component.
    pub component: String,
    /// The release, or the name the caller gives its own step.
    pub release: String,
    /// How far it has come: pending while one of its objects still needs a write, so changed
    /// values replace a failed release; else failed, else waiting, else ready.
    pub progress: Progress,
    /// Its objects, in order.
    pub writes: Vec<Write>,
}

/// One object of a step.
#[derive(Debug, Clone, PartialEq)]
pub struct Write {
    /// The object to apply, or the one to delete as the step lists it. A Secret holds its
    /// values.
    pub object: DynamicObject,
    /// Where it goes; `None` while the cluster does not serve its kind.
    pub place: Option<Place>,
    /// The namespace it goes in; `None` for a cluster-scoped object.
    pub namespace: Option<String>,
    /// What the caller sends.
    pub op: Op,
    /// What kube-apiserver warns about the apply of a namespace whose labels it changes, from a
    /// dry run. When it warns that Pods in the namespace break the `enforce` level the component
    /// declares, the namespace keeps the level it has.
    pub warnings: Vec<String>,
}

/// Where an object goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Its resource: the `apiVersion` and `kind` of the object, the plural from discovery.
    pub resource: ApiResource,
    /// Its namespace; `None` for a cluster-scoped object.
    pub namespace: Option<String>,
    /// Its name.
    pub name: String,
}

/// What the caller sends for one object.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// A server-side apply as [`crate::objects::FIELD_MANAGER`]: [`Cluster::apply`]. It is
    /// forced only at a place of [`Request::take_over`].
    Apply {
        /// The apply takes over the fields another manager owns.
        force: bool,
    },
    /// The person's layer, a release's `HelmChartConfig`: a server-side apply as
    /// [`SETTINGS_FIELD_MANAGER`] through [`Cluster::apply_settings`].
    ApplySettings,
    /// A delete with these preconditions [`Cluster::delete`]; `None` when the object is gone or
    /// already being deleted, which needs no delete. They hold the `uid` the plan read and no
    /// `resourceVersion`: the `uid` names this object, so the delete never removes one made again
    /// under the same name, while a `resourceVersion` changes on every status write of a
    /// controller and would fail the delete for no reason.
    Delete(Option<Preconditions>),
}

/// One health check of a component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// The component.
    pub component: String,
    /// The check's name.
    pub name: String,
    /// How far it has come: pending until the component's steps are ready.
    pub progress: Progress,
    /// What to do when it fails.
    pub advice: String,
    /// How long to wait, in seconds.
    pub timeout_seconds: i64,
}

/// Why there is no plan.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PlanError {
    /// The engine refuses the component.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// A read of the cluster failed.
    #[error("cannot read {what}: {error}")]
    Cluster {
        /// What the engine read.
        what: String,
        /// Why it failed.
        error: ClusterError,
    },
    /// An object on the cluster cannot be read as its kind.
    #[error(transparent)]
    Unreadable(#[from] HoldsError),
    /// The component is installed, and another tool manages it.
    #[error("{0} is installed, and the engine did not install it")]
    InstalledElsewhere(String),
    /// An object of a step exists, and the engine did not write it.
    #[error("{object} of {component} already exists, and the engine did not write it")]
    Foreign {
        /// The component.
        component: String,
        /// The object, as `Kind name`.
        object: String,
    },
    /// Removing the chart would uninstall someone else's Helm release.
    #[error("Helm has a release of {0} that the engine did not install")]
    ReleaseElsewhere(String),
    /// The helm-controller Job runs `helm install` without `--replace`, so Helm refuses a name
    /// whose history it kept after `helm uninstall --keep-history`.
    #[error(
        "only the Helm history of {release} in {namespace} remains for {component}. Remove it with `helm uninstall {release} -n {namespace}`"
    )]
    ReleaseHistory {
        /// The component.
        component: String,
        /// The Helm release name.
        release: String,
        /// The namespace of the release.
        namespace: String,
    },
    /// A different chart or installer would leave an existing Helm release behind.
    #[error(
        "{component} already uses HelmChart {chart}. Migrate the release before changing its name, namespace or installer"
    )]
    ChartChanged {
        /// The installed component.
        component: String,
        /// Its chart.
        chart: String,
    },
    /// A release is left out because another installation has its CRDs, and one of those CRDs
    /// is older than the release's.
    #[error(
        "the cluster has CustomResourceDefinition {crd} at {found} from another installation, and {component} needs {needed} or later"
    )]
    OlderCrd {
        /// The component.
        component: String,
        /// The CRD, as `plural.group`.
        crd: String,
        /// The version the cluster has.
        found: String,
        /// The version of the release.
        needed: String,
    },
    /// A CRD to write drops a version that the cluster's CRD still lists in
    /// `status.storedVersions`, so the API server holds objects at it.
    #[error(
        "CustomResourceDefinition {crd} of {component} drops {} of its stored versions; migrate its objects to a version that stays, then remove the old version from status.storedVersions",
        .versions.join(", ")
    )]
    StoredVersionDropped {
        /// The component.
        component: String,
        /// The CRD, as `plural.group`.
        crd: String,
        /// The stored versions that the new CRD lacks.
        versions: Vec<String>,
    },
    /// The install writes a person's layer, and the cluster's `HelmChartConfig` has no
    /// `spec.values`.
    #[error(
        "this cluster's HelmChartConfig has no spec.values, which holds the values a person sets"
    )]
    NoConfigValues,
    /// Installed components need the one to remove.
    #[error("{} needs {component}", .needing.join(", "))]
    NeededBy {
        /// The component to remove.
        component: String,
        /// The installed components that need it.
        needing: Vec<String>,
    },
    /// Objects of the component's custom resources, or volumes of its CSI drivers, still use the
    /// component to remove.
    #[error("{} still use {component}", .users.join(", "))]
    InUse {
        /// The component to remove.
        component: String,
        /// Each object, as `Kind namespace/name` or `Kind name`.
        users: Vec<String>,
    },
}

/// The error of a read of `what`.
fn read_error(what: impl Into<String>) -> impl FnOnce(ClusterError) -> PlanError {
    let what = what.into();
    move |error| PlanError::Cluster { what, error }
}

/// One install step against the cluster.
struct Planned {
    step: StepPlan,
    /// The engine wrote an object of the step.
    ours: bool,
    /// The engine wrote the step's `HelmChart`: the Helm release is the engine's.
    chart_ours: bool,
    /// An object of the step that exists and that the engine did not write.
    foreign: Option<String>,
}

impl<'a> World<'a> {
    /// The world of `snapshot` on the cluster of `facts`.
    ///
    /// `namespace_labels` are the labels the caller adds to each namespace an install writes,
    /// `extra` the caller's own steps of each component by id, and `moved` moves the caller's
    /// old values into the person's layer. `now` is the time that Pod readiness reads.
    #[must_use]
    pub fn new(
        snapshot: &'a Snapshot,
        facts: &'a Facts,
        namespace_labels: &'a BTreeMap<String, String>,
        extra: &'a BTreeMap<String, Vec<Step>>,
        moved: &'a Moved,
        now: Timestamp,
    ) -> Self {
        let detected = detect(&snapshot.components, &facts.cluster);
        let installations = || detected.iter().flat_map(|c| &c.installations);
        let running = installations()
            .filter(|i| i.running)
            .map(|i| i.component.clone())
            .collect();
        let capabilities = detected
            .iter()
            .filter(|c| c.installations.iter().any(|i| i.running))
            .map(|c| c.name.clone())
            .collect();
        let sources = installations()
            .map(|i| (i.component.clone(), i.source))
            .collect();
        let packaged = installations()
            .filter_map(|i| {
                Some((
                    i.component.clone(),
                    PackagedChart::new(i.packaged_chart.clone()?),
                ))
            })
            .collect();
        Self {
            snapshot,
            facts,
            namespace_labels,
            extra,
            moved,
            now,
            health: true,
            acme_registration: true,
            distribution: distribution(&facts.cluster),
            capabilities,
            running,
            sources,
            written: written(&facts.cluster).into_values().collect(),
            packaged,
        }
    }

    /// Plans steps without reading or waiting for component health checks.
    #[must_use]
    pub const fn without_health_checks(mut self) -> Self {
        self.health = false;
        self
    }

    /// Counts an ACME issuer as ready before its account registers, for a cluster that cannot
    /// reach the ACME server. Without it, an issuer's step waits for its `Ready` condition.
    #[must_use]
    pub const fn without_acme_registration(mut self) -> Self {
        self.acme_registration = false;
        self
    }

    fn target(&self) -> Target<'_> {
        Target {
            distribution: self.distribution.map(Distribution::as_str),
            platform: &self.facts.platform,
            architectures: &self.facts.architectures,
            kube_version: &self.facts.cluster.version,
            capabilities: &self.capabilities,
            components: &self.running,
            written: &self.written,
            packaged: &self.packaged,
            namespace_labels: self.namespace_labels,
        }
    }

    /// The files of the manifest releases that the plan of `action` on `component` reads: the
    /// caller downloads them, checks each with [`crate::steps::verify`] and passes them in
    /// [`Request::manifests`].
    ///
    /// # Errors
    ///
    /// The component, or one an install needs, is refused, or the catalog lists no digest for a
    /// file.
    pub fn downloads(&self, action: Action, component: &str) -> Result<Vec<Download>, PlanError> {
        let files: Vec<&ComponentFile> = match action {
            Action::Install => {
                let order = install::components(self.snapshot, component, &self.target())?;
                let targets = self.targets(&order);
                order
                    .iter()
                    .chain(targets.iter().filter(|c| self.packaged.contains_key(*c)))
                    .filter_map(|c| self.snapshot.components.get(c))
                    .collect()
            }
            Action::Remove => {
                let file = self
                    .snapshot
                    .components
                    .get(component)
                    .ok_or_else(|| Refusal::Unknown(component.to_owned()))?;
                let remaining: Vec<_> = (self.written.iter())
                    .filter(|c| *c != component)
                    .cloned()
                    .collect();
                let remaining = self.targets(&remaining);
                let targets = self.targets(&[component.to_owned()]);
                let rewritten = targets
                    .into_iter()
                    .filter(|c| self.packaged.contains_key(c) && remaining.contains(c));
                std::iter::once(file)
                    .chain(rewritten.filter_map(|c| self.snapshot.components.get(&c)))
                    .collect()
            }
        };
        let mut all = Vec::new();
        for file in files {
            all.extend(downloads(file)?);
        }
        Ok(all)
    }

    /// The plan of `request` on `cluster`. `random` fills its buffer with random bytes for the
    /// generated inputs.
    ///
    /// # Errors
    ///
    /// A refusal of the engine or of the cluster's state, as [`PlanError`] lists them, and a
    /// read of the cluster that fails.
    pub async fn plan(
        &self,
        cluster: &impl Cluster,
        request: &Request<'_>,
        random: &mut (impl FnMut(&mut [u8]) -> Result<(), String> + Send),
    ) -> Result<Plan, PlanError> {
        match request.action {
            Action::Install => self.install(cluster, request, random).await,
            Action::Remove => self.remove(cluster, request).await,
        }
    }

    /// A replacement installer may not name the old chart at all.
    fn refuse_changed_charts(&self, components: &[String]) -> Result<(), PlanError> {
        let facts = &self.facts.cluster;
        for (key, id) in written(facts) {
            if !components.contains(&id) {
                continue;
            }
            let release = facts
                .k3s_helm_chart_labels
                .get(&key)
                .and_then(|l| l.get(RELEASE));
            let same = self.snapshot.components.get(&id).is_some_and(|file| {
                file.declaration
                    .releases
                    .iter()
                    .filter_map(Release::helm)
                    .any(|chart| {
                        key == format!("{CHART_NAMESPACE}/{}", chart.helm_name())
                            && release.is_none_or(|name| name == &chart.name)
                    })
            });
            if !same {
                return Err(PlanError::ChartChanged {
                    component: id,
                    chart: key,
                });
            }
        }
        Ok(())
    }

    /// What earlier installs of `components` wrote: the `spec.values` of the `HelmChartConfig`
    /// of each chart release, the [`INPUTS`] of each inline release, and the keys of each Secret,
    /// where the engine wrote them for the component. A release whose layer the caller's [`Moved`]
    /// changes goes into the second set, as `component/release`, and so does one whose
    /// `HelmChartConfig` has another failure policy.
    async fn kept(
        &self,
        cluster: &impl Cluster,
        components: &[String],
    ) -> Result<(Values, BTreeSet<String>), PlanError> {
        self.refuse_changed_charts(components)?;
        let mut kept = Values::new();
        let mut unmigrated = BTreeSet::new();
        for id in components {
            let Some(file) = self.snapshot.components.get(id) else {
                continue;
            };
            let mut settings = Settings::default();
            for release in file.declaration.releases.iter().filter_map(Release::helm) {
                let name = release.helm_name();
                let chart = find::<HelmChart>(cluster, Some(CHART_NAMESPACE), name, id).await?;
                if chart
                    .as_ref()
                    .is_some_and(|c| helm_namespace(c) != Some(release.namespace.as_str()))
                {
                    return Err(PlanError::ChartChanged {
                        component: id.clone(),
                        chart: name.to_owned(),
                    });
                }
                let what = format!("HelmChartConfig {name}");
                let config = cluster
                    .get(&erase::<HelmChartConfig>(), Some(CHART_NAMESPACE), name)
                    .await
                    .map_err(read_error(&what))?;
                let config = match config {
                    Some(c) if ours(&c.metadata, id) => {
                        Some(parse::<HelmChartConfig>(&c).map_err(read_error(what))?.spec)
                    }
                    Some(_) if chart.is_some() => {
                        return Err(PlanError::Foreign {
                            component: id.clone(),
                            object: what,
                        });
                    }
                    _ => None,
                };
                if (config.as_ref())
                    .is_some_and(|c| c.failure_policy != Some(self.facts.failure_policy))
                {
                    unmigrated.insert(format!("{id}/{}", release.name));
                }
                let mut layer = config.and_then(|c| c.values).unwrap_or_default();
                if let Some(chart) = chart
                    && let Some(moved) = (self.moved)(file, &release.name, &chart.metadata, &layer)
                {
                    unmigrated.insert(format!("{id}/{}", release.name));
                    layer = moved;
                }
                if !layer.is_empty() {
                    settings.releases.insert(release.name.clone(), layer);
                }
            }
            for (release, holder) in input_holders(file) {
                let Some(place) = self.place(&holder) else {
                    continue;
                };
                let what = format!("{} {}", place.resource.kind, place.name);
                let layer = cluster
                    .get(&place.resource, place.namespace.as_deref(), &place.name)
                    .await
                    .map_err(read_error(what))?
                    .filter(|o| ours(&o.metadata, id))
                    .and_then(|o| o.metadata.annotations?.remove(INPUTS))
                    .and_then(|a| serde_json::from_str::<Map<String, Value>>(&a).ok())
                    .unwrap_or_default();
                if !layer.is_empty() {
                    settings.releases.insert(release, layer);
                }
            }
            let mut secrets = BTreeMap::new();
            for (_, at) in file.declaration.secrets() {
                let namespace = at.namespace.clone().unwrap_or_default();
                let key = (namespace.clone(), at.name.clone());
                if !secrets.contains_key(&key) {
                    let found = our_secret(cluster, &namespace, &at.name, id).await?;
                    secrets.insert(key.clone(), found);
                }
                let value = secrets
                    .get(&key)
                    .and_then(Option::as_ref)
                    .and_then(|values| values.get(&at.key))
                    .and_then(|b| String::from_utf8(b.clone()).ok());
                if let Some(value) = value {
                    settings.secrets.insert(secret_key(at), value);
                }
            }
            if settings != Settings::default() {
                kept.insert(id.clone(), settings);
            }
        }
        Ok((kept, unmigrated))
    }

    /// The cluster's Service addresses, read only when a component of `order` needs the engine
    /// to pick a `ClusterIP` that is neither given nor kept.
    async fn addresses(
        &self,
        cluster: &impl Cluster,
        order: &[String],
        given: &Values,
        kept: &Values,
    ) -> Result<Option<ServiceAddresses>, PlanError> {
        let needed = order.iter().any(|id| {
            self.snapshot.components.get(id).is_some_and(|file| {
                file.declaration.inputs.iter().any(|input| {
                    input.generate == Some(Generate::ClusterIp)
                        && [given, kept]
                            .iter()
                            .all(|v| v.get(id).and_then(|s| held(s, input)).is_none())
                })
            })
        });
        if !needed {
            return Ok(None);
        }
        let what = "the cluster's Service addresses";
        let cidrs = list::<ServiceCIDR>(cluster, what)
            .await?
            .into_iter()
            .flat_map(|c| c.spec.and_then(|s| s.cidrs).unwrap_or_default())
            .collect();
        let taken = list::<IPAddress>(cluster, what)
            .await?
            .into_iter()
            .filter_map(|a| a.metadata.name?.parse().ok())
            .collect();
        Ok(Some(ServiceAddresses { cidrs, taken }))
    }

    /// Refuses a component that is installed and that the engine did not install.
    fn refuse_installed_elsewhere(&self, id: &str) -> Result<(), PlanError> {
        if self.sources.get(id).is_some_and(|s| !plannable(*s)) {
            return Err(PlanError::InstalledElsewhere(id.to_owned()));
        }
        Ok(())
    }

    /// Refuses an install that writes a person's layer when the cluster's `HelmChartConfig` has
    /// no `spec.values`.
    fn refuse_without_config_values(&self, install: &Install) -> Result<(), PlanError> {
        if !self.facts.config_values
            && install
                .steps
                .iter()
                .flat_map(|s| &s.objects)
                .any(|d| d.field_manager == SETTINGS_FIELD_MANAGER)
        {
            return Err(PlanError::NoConfigValues);
        }
        Ok(())
    }

    async fn install(
        &self,
        cluster: &impl Cluster,
        request: &Request<'_>,
        random: &mut (impl FnMut(&mut [u8]) -> Result<(), String> + Send),
    ) -> Result<Plan, PlanError> {
        let id = request.component;
        self.refuse_installed_elsewhere(id)?;
        let (install, unmigrated) = self.engine_install(cluster, request, random).await?;
        self.refuse_without_config_values(&install)?;
        let missing = install.missing();
        let mut steps: Vec<StepPlan> = Vec::new();
        let mut ours = false;
        let mut charts = BTreeSet::new();
        let mut warnings = install.warnings;
        let mut checks: Vec<Check> = Vec::new();
        let mut checked = BTreeSet::new();
        let mut held = false;
        for (i, step) in install.steps.iter().enumerate() {
            let steps_ready = steps.iter().all(|s| s.progress == Progress::Ready);
            let checks_ready = checks.iter().all(|c| c.progress == Progress::Ready);
            held |= steps_ready && !checks_ready;
            let later = install.steps.get(i + 1..).unwrap_or_default();
            let planned = self
                .install_step(
                    cluster,
                    step,
                    later,
                    steps_ready && checks_ready,
                    &unmigrated,
                    request.take_over,
                )
                .await?;
            if planned.foreign.is_some()
                && let Some(values) = config_values(step)
            {
                warnings.push(Warning::Unchanged {
                    component: step.component.clone(),
                    values,
                });
                continue;
            }
            if let Some(object) = planned.foreign {
                return Err(PlanError::Foreign {
                    component: step.component.clone(),
                    object,
                });
            }
            ours |= planned.ours;
            if planned.chart_ours {
                charts.insert((step.component.clone(), step.release.clone()));
            }
            steps.push(planned.step);
            // A target written again after its contributor is not waited for twice.
            let next_other = later.first().is_none_or(|s| s.component != step.component);
            if self.health
                && next_other
                && install.components.contains(&step.component)
                && let Some(file) = self.snapshot.components.get(&step.component)
                && checked.insert(step.component.clone())
            {
                let ready = steps.iter().all(|s| s.progress == Progress::Ready);
                checks.extend(self.checks(cluster, file, ready).await?);
            }
        }
        self.refuse_releases_elsewhere(&install.steps, &charts)?;
        let ready = steps.iter().all(|s| s.progress == Progress::Ready);
        for component in install.components.iter().filter(|_| self.health) {
            let Some(file) = self.snapshot.components.get(component) else {
                continue;
            };
            if checked.insert(component.clone()) {
                checks.extend(self.checks(cluster, file, ready).await?);
            }
        }
        let done = ready && checks.iter().all(|c| c.progress == Progress::Ready);
        Ok(Plan {
            action: Action::Install,
            components: install.components,
            steps,
            checks,
            warnings,
            settings: install.settings,
            secrets: install.secrets,
            leftovers: Vec::new(),
            done,
            held,
            missing,
            ours,
        })
    }

    /// Refuses a release name held by another installation or its history. `charts` are the steps,
    /// as `(component, release)`, whose `HelmChart` the engine wrote: each release is checked on
    /// its own, as a component can have one release from the engine and another from `helm`.
    fn refuse_releases_elsewhere(
        &self,
        steps: &[Step],
        charts: &BTreeSet<(String, String)>,
    ) -> Result<(), PlanError> {
        let cluster = &self.facts.cluster;
        for step in steps {
            if config_values(step).is_some()
                || charts.contains(&(step.component.clone(), step.release.clone()))
            {
                continue;
            }
            let Some(release) = self
                .snapshot
                .components
                .get(&step.component)
                .and_then(|file| file.declaration.release(&step.release))
                .and_then(Release::helm)
            else {
                continue;
            };
            let name = format!("{}/{}", release.namespace, release.helm_name());
            if cluster.helm_releases.contains(&name) {
                return Err(PlanError::ReleaseElsewhere(step.component.clone()));
            }
            if cluster.uninstalled_releases.contains(&name) {
                return Err(PlanError::ReleaseHistory {
                    component: step.component.clone(),
                    release: release.helm_name().to_owned(),
                    namespace: release.namespace.clone(),
                });
            }
        }
        Ok(())
    }

    /// One step of an install: how far it has come, its objects, and whether the engine wrote
    /// one of them. An object whose kind the cluster does not serve waits for an earlier step,
    /// and fails once those are ready.
    ///
    /// An object a `later` step of the plan writes again is also current when it holds that
    /// write: a target written before its contributor and again after it is done once it has
    /// the contributor's values. The `HelmChart` of a release in `unmigrated` is written again.
    async fn install_step(
        &self,
        cluster: &impl Cluster,
        step: &Step,
        later: &[Step],
        earlier_ready: bool,
        unmigrated: &BTreeSet<String>,
        take_over: &[Place],
    ) -> Result<Planned, PlanError> {
        let mut progress = Vec::new();
        let mut writes = Vec::new();
        let mut ours_found = false;
        let mut chart_ours = false;
        let mut foreign = None;
        let moved = unmigrated.contains(&format!("{}/{}", step.component, step.release));
        let chart_is_ours = self.crds_chart_is_ours(cluster, step).await;
        for desired in &step.objects {
            let kind = kind(&desired.object);
            let Some(place) = self.place(desired) else {
                progress.push(if earlier_ready {
                    Progress::Failed(format!("the cluster does not serve {kind}"))
                } else {
                    Progress::Pending
                });
                writes.push(Write {
                    object: desired.object.clone(),
                    place: None,
                    namespace: Some(desired.namespace.clone()).filter(|n| !n.is_empty()),
                    op: op(desired, false),
                    warnings: Vec::new(),
                });
                continue;
            };
            let mut body = desired.object.clone();
            if let Some(namespace) = &place.namespace {
                body.metadata.namespace = Some(namespace.clone());
            }
            let mut found = read(cluster, &place).await?;
            let adopted = found.as_ref().is_some_and(|f| made_by_helm(kind, f));
            let helm_only = found.as_ref().is_some_and(only_helm_and_us);
            let write_op = op(
                desired,
                take_over.contains(&place) || adopted && helm_only && chart_is_ours,
            );
            if kind == Secret::KIND {
                with_our_values(cluster, &place, &step.component, found.as_mut()).await?;
            }
            refuse_dropped_stored_versions(&step.component, &body, found.as_ref())?;
            let mut warnings = Vec::new();
            if let Some(found) = &found {
                if kind == Namespace::KIND {
                    if relabels(&body, found) {
                        warnings = dry_run_warnings(cluster, &place, &body).await;
                        if warnings.iter().any(|w| breaks_level(w)) {
                            keep_level(&mut body.metadata, &found.metadata);
                        }
                    }
                } else if ours(&found.metadata, &step.component) {
                    ours_found = true;
                    chart_ours |= kind == HelmChart::KIND;
                } else if !adopted {
                    foreign.get_or_insert_with(|| format!("{kind} {}", place.name));
                }
            }
            let again = later
                .iter()
                .flat_map(|s| &s.objects)
                .rev()
                // A component that shares the namespace can declare a level that refuses the
                // Pods of this one.
                .filter(|_| kind != Namespace::KIND)
                .find(|d| self.place(d).as_ref() == Some(&place));
            let pending = match &found {
                Some(_) if moved && kind == HelmChart::KIND => true,
                Some(found) => {
                    let again = again.map(|d| &d.object);
                    lacks(&body, again, found)?
                        && match self.with_policy_in_effect(cluster, &place, found).await? {
                            Some(found) => lacks(&body, again, &found)?,
                            None => true,
                        }
                }
                None => false,
            };
            progress.push(if pending {
                Progress::Pending
            } else {
                self.progress(cluster, &place, found.as_ref()).await?
            });
            writes.push(Write {
                object: body,
                namespace: place.namespace.clone(),
                place: Some(place),
                op: write_op,
                warnings,
            });
        }
        Ok(Planned {
            step: StepPlan {
                component: step.component.clone(),
                release: step.release.clone(),
                progress: combine(progress),
                writes,
            },
            ours: ours_found,
            chart_ours,
            foreign,
        })
    }

    /// Whether `step` is the CRD release `<chart>-crds` of a Helm release whose `HelmChart` the
    /// engine wrote. Helm made the CRDs of that chart and never upgrades them, so the engine
    /// writes them over Helm's fields. A chart that the engine does not own is not this
    /// component's to upgrade: its CRDs need a take-over.
    async fn crds_chart_is_ours(&self, cluster: &impl Cluster, step: &Step) -> bool {
        let Some(release) = step.release.strip_suffix("-crds") else {
            return false;
        };
        let Some(chart) = self
            .snapshot
            .components
            .get(&step.component)
            .and_then(|file| file.declaration.release(release))
            .and_then(Release::helm)
        else {
            return false;
        };
        cluster
            .get(
                &erase::<HelmChart>(),
                Some(CHART_NAMESPACE),
                chart.helm_name(),
            )
            .await
            .ok()
            .flatten()
            .is_some_and(|found| ours(&found.metadata, &step.component))
    }

    async fn remove(
        &self,
        cluster: &impl Cluster,
        request: &Request<'_>,
    ) -> Result<Plan, PlanError> {
        let (id, manifests) = (request.component, request.manifests);
        let file = self
            .snapshot
            .components
            .get(id)
            .ok_or_else(|| Refusal::Unknown(id.to_owned()))?;
        let installed: BTreeSet<String> = self.running.union(&self.written).cloned().collect();
        let needing = needed_by(self.snapshot, id, &installed);
        if !needing.is_empty() {
            return Err(PlanError::NeededBy {
                component: id.to_owned(),
                needing: needing.into_iter().map(str::to_owned).collect(),
            });
        }
        let own = removal_steps_of(
            file,
            &self.snapshot.index.catalog.version,
            manifests,
            self.namespace_labels,
            self.extra.get(id).map_or(&[], Vec::as_slice),
        )?;
        let mut ours_found = false;
        let mut leftovers = file.declaration.leftovers.clone();
        leftovers.extend(input_secrets(file));
        let (rewrites, emptied) = self
            .rewrites_without(cluster, id, manifests, request.take_over)
            .await?;
        let mut steps: Vec<StepPlan> = rewrites.into_iter().map(|p| p.step).collect();
        for step in own.iter().rev().chain(&emptied) {
            let mut writes = Vec::new();
            let mut progress = Vec::new();
            for desired in step.objects.iter().rev() {
                if kind(&desired.object) == Namespace::KIND {
                    if let Some(name) = &desired.object.metadata.name {
                        leftovers.push(format!("namespaces/{name}"));
                    }
                    continue;
                }
                let Some(place) = self.place(desired) else {
                    continue;
                };
                let found = read(cluster, &place)
                    .await?
                    .filter(|o| ours(&o.metadata, &step.component));
                // A release whose layer was never written has no settings config to delete.
                if desired.field_manager == SETTINGS_FIELD_MANAGER && found.is_none() {
                    continue;
                }
                if matches!(
                    place.resource.kind.as_str(),
                    CustomResourceDefinition::KIND
                        | PersistentVolume::KIND
                        | PersistentVolumeClaim::KIND
                ) {
                    if found.is_some() {
                        leftovers.push(format!("{}/{}", place.resource.plural, place.name));
                    }
                    continue;
                }
                ours_found |= found.is_some();
                progress.push(gone(&place.resource.kind, found.as_ref()));
                let preconditions = delete_preconditions(found);
                writes.push(Write {
                    object: desired.object.clone(),
                    namespace: place.namespace.clone(),
                    place: Some(place),
                    op: Op::Delete(preconditions),
                    warnings: Vec::new(),
                });
            }
            if writes.is_empty() {
                continue;
            }
            steps.push(StepPlan {
                component: step.component.clone(),
                release: step.release.clone(),
                progress: combine(progress),
                writes,
            });
        }
        if ours_found {
            self.still_used(cluster, file).await?;
        }
        Ok(Plan {
            action: Action::Remove,
            components: vec![id.to_owned()],
            done: steps.iter().all(|s| s.progress == Progress::Ready),
            steps,
            checks: Vec::new(),
            warnings: Vec::new(),
            settings: Vec::new(),
            secrets: Vec::new(),
            leftovers,
            held: false,
            missing: None,
            ours: ours_found,
        })
    }

    /// The engine's install of `request`, with the given values over the kept ones, and the
    /// releases whose layer the caller moved. A step the cluster has no
    /// use for keeps only its namespaces: the engine writes each namespace in the first release
    /// that uses it, and later releases need it.
    async fn engine_install(
        &self,
        cluster: &impl Cluster,
        request: &Request<'_>,
        random: &mut (impl FnMut(&mut [u8]) -> Result<(), String> + Send),
    ) -> Result<(Install, BTreeSet<String>), PlanError> {
        let id = request.component;
        let target = self.target();
        let order = install::components(self.snapshot, id, &target)?;
        // A contribution writes its target's chart again, with the target's kept values.
        let targets = self.targets(&order);
        let written: Vec<String> = order
            .iter()
            .chain(&targets)
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let (kept, unmigrated) = self.kept(cluster, &written).await?;
        let packaged = self.packaged_targets(cluster, &targets).await?;
        let addresses = self
            .addresses(cluster, &order, request.given, &kept)
            .await?;
        let inputs = Inputs {
            given: request.given,
            kept: &kept,
            addresses: addresses.as_ref(),
            unmigrated: &unmigrated,
        };
        let target = Target {
            packaged: &packaged,
            ..target
        };
        let mut install = install::install(
            self.snapshot,
            id,
            &target,
            request.manifests,
            inputs,
            self.extra,
            random,
        )?;
        for step in &mut install.steps {
            if self.skipped(cluster, step).await? {
                refuse_older_crds(cluster, step).await?;
                step.objects.retain(|d| kind(&d.object) == Namespace::KIND);
            }
        }
        install.steps.retain(|s| !s.objects.is_empty());
        set_failure_policy(&mut install.steps, self.facts.failure_policy);
        Ok((install, unmigrated))
    }

    /// Whether the install leaves the step out: the cluster's Kubernetes is outside the step's
    /// range, or it already has what the release installs.
    async fn skipped(&self, cluster: &impl Cluster, step: &Step) -> Result<bool, PlanError> {
        let version = &self.facts.cluster.version;
        let elsewhere = (step.kube_version.as_deref())
            .is_some_and(|range| !kube_version::admits(range, version).unwrap_or(false));
        Ok(elsewhere || already_present(cluster, step).await?)
    }

    /// The components that `ids` add values to.
    fn targets(&self, ids: &[String]) -> Vec<String> {
        let mut targets: Vec<_> = ids
            .iter()
            .filter_map(|id| self.snapshot.components.get(id))
            .flat_map(|f| &f.declaration.contributes)
            .map(|c| c.target.component.clone())
            .collect();
        targets.sort_unstable();
        targets.dedup();
        targets
    }

    /// The packaged charts, each marked when someone else wrote its `HelmChartConfig`; read
    /// before the engine checks the version of a config it would write.
    async fn packaged_targets(
        &self,
        cluster: &impl Cluster,
        targets: &[String],
    ) -> Result<BTreeMap<String, PackagedChart>, PlanError> {
        let mut packaged = self.packaged.clone();
        if self
            .facts
            .served
            .iter()
            .any(|r| r.group == HelmChartConfig::GROUP && r.kind == HelmChartConfig::KIND)
        {
            for component in targets {
                let Some(chart) = packaged.get_mut(component) else {
                    continue;
                };
                let name = chart.name();
                let config = cluster
                    .get(&erase::<HelmChartConfig>(), Some(CHART_NAMESPACE), name)
                    .await
                    .map_err(read_error(format!("HelmChartConfig {name}")))?;
                if config.is_some_and(|o| !ours(&o.metadata, component)) {
                    chart.keep_config();
                }
            }
        }
        Ok(packaged)
    }

    /// The steps that write the targets of `id`'s contributions again without them, and the ones
    /// of those that leave a config empty. The engine leaves a config it did not write as it is,
    /// and keeps a config that has values in `spec.values`, the person's layer.
    ///
    /// A removal runs them first, so helm-controller installs each target without the values
    /// before the objects it used go, and deletes an empty config last.
    async fn rewrites_without(
        &self,
        cluster: &impl Cluster,
        id: &str,
        manifests: &Manifests,
        take_over: &[Place],
    ) -> Result<(Vec<Planned>, Vec<Step>), PlanError> {
        let targets = self.targets(&[id.to_owned()]);
        let (kept, unmigrated) = self.kept(cluster, &targets).await?;
        let packaged = self.packaged_targets(cluster, &targets).await?;
        let inputs = Inputs {
            given: &Values::new(),
            kept: &kept,
            addresses: None,
            unmigrated: &unmigrated,
        };
        let target = Target {
            packaged: &packaged,
            ..self.target()
        };
        let mut rewrites = install::without(self.snapshot, id, &target, manifests, inputs)?;
        set_failure_policy(&mut rewrites, self.facts.failure_policy);
        let mut planned_steps: Vec<Planned> = Vec::new();
        let mut emptied = Vec::new();
        for mut step in rewrites {
            if self.skipped(cluster, &step).await? {
                step.objects.retain(|d| kind(&d.object) == Namespace::KIND);
                if step.objects.is_empty() {
                    continue;
                }
            }
            let mut empty = config_values(&step).is_some_and(|v| v.is_empty());
            if empty {
                let found = match step.objects.first().and_then(|d| self.place(d)) {
                    Some(place) => read(cluster, &place).await?,
                    None => None,
                };
                // A config already deleted has no values to clear.
                let Some(found) = found else {
                    continue;
                };
                empty = parse::<HelmChartConfig>(&found)
                    .ok()
                    .and_then(|c| c.spec.values)
                    .is_none_or(|v| v.is_empty());
            }
            let earlier_ready = planned_steps
                .iter()
                .all(|s| s.step.progress == Progress::Ready);
            let planned = self
                .install_step(cluster, &step, &[], earlier_ready, &unmigrated, take_over)
                .await?;
            if planned.foreign.is_some() {
                continue;
            }
            if empty {
                emptied.push(step);
            }
            planned_steps.push(planned);
        }
        Ok((planned_steps, emptied))
    }

    /// Refuses a removal while objects of the component's custom resources are in use, or volumes
    /// use its CSI drivers [installers]. An object is in use when the engine wrote it for another
    /// component, or when nobody labelled it and it is outside the component's namespaces.
    ///
    /// [installers]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/installers.mdx
    async fn still_used(
        &self,
        cluster: &impl Cluster,
        file: &ComponentFile,
    ) -> Result<(), PlanError> {
        let d = &file.declaration;
        let own: BTreeSet<&str> = d.releases.iter().filter_map(Release::namespace).collect();
        let mut users = Vec::new();
        for crd in &d.detection.crds {
            if d.internal_crds.contains(crd) {
                continue;
            }
            let Some((plural, group)) = crd.split_once('.') else {
                continue;
            };
            let Some(served) =
                (self.facts.served.iter()).find(|r| r.group == group && r.resource == plural)
            else {
                continue;
            };
            // The facts are older than this list. Deleting a CRD deletes its objects, and its API
            // answers 404 once the CRD is gone, so a 404 means no objects [k8s-crd-finalizer].
            //
            // [k8s-crd-finalizer]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiextensions-apiserver/pkg/controller/finalizer/crd_finalizer.go
            let objects = match cluster.list(&api_resource(served), None, None).await {
                Ok(objects) => objects,
                Err(error) if error.is_not_found() => continue,
                Err(error) => return Err(read_error(format!("{crd} objects"))(error)),
            };
            for object in objects {
                let namespace = object.metadata.namespace.clone().unwrap_or_default();
                let written_for = (object.metadata.labels.as_ref()).and_then(|l| l.get(COMPONENT));
                let user = written_for.map_or_else(
                    || !own.contains(namespace.as_str()),
                    |component| *component != file.id,
                );
                if user {
                    let name = object.metadata.name.unwrap_or_default();
                    users.push(if namespace.is_empty() {
                        format!("{} {name}", served.kind)
                    } else {
                        format!("{} {namespace}/{name}", served.kind)
                    });
                }
            }
        }
        if !d.detection.csi_drivers.is_empty() {
            for volume in list::<PersistentVolume>(cluster, "the cluster's volumes").await? {
                let driver = (volume.spec.as_ref())
                    .and_then(|s| s.csi.as_ref())
                    .map(|c| c.driver.clone());
                if driver.is_some_and(|d| file.declaration.detection.csi_drivers.contains(&d)) {
                    users.push(format!(
                        "PersistentVolume {}",
                        volume.metadata.name.unwrap_or_default()
                    ));
                }
            }
        }
        if users.is_empty() {
            return Ok(());
        }
        Err(PlanError::InUse {
            component: file.id.clone(),
            users,
        })
    }

    /// Where an object goes: its resource from discovery and its namespace; `None` while the
    /// cluster does not serve its kind.
    fn place(&self, desired: &Desired) -> Option<Place> {
        let types = desired.object.types.as_ref()?;
        let metadata = &desired.object.metadata;
        let name = metadata.name.clone()?;
        let (group, version) = types
            .api_version
            .split_once('/')
            .unwrap_or(("", &types.api_version));
        let served =
            (self.facts.served.iter()).find(|r| r.group == group && r.kind == types.kind)?;
        let namespace = served.namespaced.then(|| {
            metadata
                .namespace
                .clone()
                .unwrap_or_else(|| desired.namespace.clone())
        });
        Some(Place {
            resource: ApiResource {
                group: group.to_owned(),
                version: version.to_owned(),
                api_version: types.api_version.clone(),
                kind: types.kind.clone(),
                plural: served.resource.clone(),
            },
            namespace: namespace.filter(|n| !n.is_empty()),
            name,
        })
    }

    /// The `HelmChart` `found` with the failure policy of its `HelmChartConfig`, when that is the
    /// one the engine writes. helm-controller takes the policy of the config over the chart's, and
    /// starts no Job when nothing else of the chart changes [helm-controller], so a write of the
    /// chart's own policy would wait for a Job that never comes.
    ///
    /// [helm-controller]: https://github.com/k3s-io/helm-controller/blob/v0.17.13/pkg/controllers/chart/chart.go
    #[expect(
        clippy::disallowed_methods,
        reason = "the spec of a chart may hold fields that the partial type would drop"
    )]
    async fn with_policy_in_effect(
        &self,
        cluster: &impl Cluster,
        place: &Place,
        found: &DynamicObject,
    ) -> Result<Option<DynamicObject>, PlanError> {
        if place.resource.kind != HelmChart::KIND {
            return Ok(None);
        }
        let what = format!("HelmChartConfig {}", place.name);
        let config = cluster
            .get(
                &erase::<HelmChartConfig>(),
                Some(CHART_NAMESPACE),
                &place.name,
            )
            .await
            .map_err(read_error(what.clone()))?
            .map(|o| parse::<HelmChartConfig>(&o))
            .transpose()
            .map_err(read_error(what))?;
        let policy = self.facts.failure_policy;
        if config.and_then(|c| c.spec.failure_policy) != Some(policy) {
            return Ok(None);
        }
        let mut found = found.clone();
        if let Some(Value::Object(spec)) = found.data.get_mut("spec") {
            spec.insert("failurePolicy".to_owned(), json!(policy));
        }
        Ok(Some(found))
    }

    async fn progress(
        &self,
        cluster: &impl Cluster,
        place: &Place,
        found: Option<&DynamicObject>,
    ) -> Result<Progress, PlanError> {
        let Some(found) = found else {
            return Ok(Progress::Pending);
        };
        let kind = place.resource.kind.as_str();
        if kind == HelmChartConfig::KIND {
            let what = format!("HelmChart {}", place.name);
            let chart = cluster
                .get(&erase::<HelmChart>(), Some(CHART_NAMESPACE), &place.name)
                .await
                .map_err(read_error(what.clone()))?
                .map(|o| parse::<HelmChart>(&o))
                .transpose()
                .map_err(read_error(what))?
                .unwrap_or_default();
            let job = job(cluster, &chart).await?;
            let progress = config_progress(&found.metadata, &chart, job.as_ref());
            return helm_progress(cluster, &chart, progress).await;
        }
        if kind != HelmChart::KIND {
            return Ok(component_object_progress(
                &place.resource.group,
                kind,
                found,
                self.now,
                self.acme_registration,
            ));
        }
        let chart: HelmChart = parse(found).unwrap_or_default();
        let job = job(cluster, &chart).await?;
        helm_progress(cluster, &chart, chart_progress(&chart, job.as_ref())).await
    }

    /// The health checks of `file`: read once its steps are `ready`, pending before.
    async fn checks(
        &self,
        cluster: &impl Cluster,
        file: &ComponentFile,
        ready: bool,
    ) -> Result<Vec<Check>, PlanError> {
        let mut checks = Vec::new();
        for check in &file.declaration.health {
            let resource = health_resource(&check.resource, &self.facts.served);
            let progress = match resource {
                Some(resource) if ready => {
                    let objects = check_objects(cluster, file, check, resource).await?;
                    check_progress(check, resource, &objects, self.now)
                }
                None if ready => Progress::Waiting(Awaited::absent(&check.resource)),
                Some(_) | None => Progress::Pending,
            };
            checks.push(Check {
                component: file.id.clone(),
                name: check.name.clone(),
                progress,
                advice: check.advice.clone(),
                timeout_seconds: timeout_seconds(&check.timeout),
            });
        }
        Ok(checks)
    }
}

/// Whether the engine plans a component installed as `source`: one it installed, or one that no
/// tool it knows manages. It refuses the others.
const fn plannable(source: InstallSource) -> bool {
    match source {
        InstallSource::Zeabur | InstallSource::Other => true,
        InstallSource::K3s
        | InstallSource::Rke2
        | InstallSource::HelmChart
        | InstallSource::Helm => false,
    }
}

/// The preconditions of deleting `found`: its `uid` only, see [`Op::Delete`]. `None` when it is
/// gone or already being deleted, which needs no second delete.
fn delete_preconditions(found: Option<DynamicObject>) -> Option<Preconditions> {
    found
        .filter(|o| o.metadata.deletion_timestamp.is_none())
        .map(|o| Preconditions {
            uid: o.metadata.uid,
            resource_version: None,
        })
}

/// How the caller sends `desired`; `taken` when its place is one the caller takes over.
fn op(desired: &Desired, taken: bool) -> Op {
    if desired.field_manager == SETTINGS_FIELD_MANAGER {
        Op::ApplySettings
    } else {
        Op::Apply { force: taken }
    }
}

fn erase<K: kube_core::Resource<DynamicType = ()>>() -> ApiResource {
    ApiResource::erase::<K>(&())
}

fn api_resource(served: &ServedResource) -> ApiResource {
    ApiResource {
        group: served.group.clone(),
        version: served.version.clone(),
        api_version: if served.group.is_empty() {
            served.version.clone()
        } else {
            format!("{}/{}", served.group, served.version)
        },
        kind: served.kind.clone(),
        plural: served.resource.clone(),
    }
}

fn parse<T: serde::de::DeserializeOwned>(object: &DynamicObject) -> Result<T, ClusterError> {
    serde_json::to_value(object)
        .and_then(serde_json::from_value)
        .map_err(|e| ClusterError::Decode(e.to_string()))
}

fn kind(object: &DynamicObject) -> &str {
    object.types.as_ref().map_or("", |t| t.kind.as_str())
}

async fn read(cluster: &impl Cluster, place: &Place) -> Result<Option<DynamicObject>, PlanError> {
    cluster
        .get(&place.resource, place.namespace.as_deref(), &place.name)
        .await
        .map_err(read_error(format!(
            "{} {}",
            place.resource.kind, place.name
        )))
}

/// Every object of the built-in kind `K`, decoded.
async fn list<K>(cluster: &impl Cluster, what: &str) -> Result<Vec<K>, PlanError>
where
    K: kube_core::Resource<DynamicType = ()> + serde::de::DeserializeOwned,
{
    cluster
        .list(&erase::<K>(), None, None)
        .await
        .and_then(|objects| objects.iter().map(parse).collect())
        .map_err(read_error(what))
}

/// An object the engine wrote for `component`, typed; `None` when there is none.
async fn find<K>(
    cluster: &impl Cluster,
    namespace: Option<&str>,
    name: &str,
    component: &str,
) -> Result<Option<K>, PlanError>
where
    K: kube_core::Resource<DynamicType = ()> + serde::de::DeserializeOwned,
{
    let found = cluster
        .get(&erase::<K>(), namespace, name)
        .await
        .map_err(read_error(format!("{} {name}", K::kind(&()))))?;
    Ok(found
        .filter(|o| ours(&o.metadata, component))
        .and_then(|o| parse(&o).ok()))
}

/// The values of the Secret the engine wrote for `component`, read only to keep them.
async fn our_secret(
    cluster: &impl Cluster,
    namespace: &str,
    name: &str,
    component: &str,
) -> Result<Option<BTreeMap<String, Vec<u8>>>, PlanError> {
    if find::<Secret>(cluster, Some(namespace), name, component)
        .await?
        .is_none()
    {
        return Ok(None);
    }
    cluster
        .secret_data(namespace, name)
        .await
        .map_err(read_error(format!("Secret {name}")))
}

/// Where helm-controller puts the release.
fn helm_namespace(chart: &HelmChart) -> Option<&str> {
    chart
        .spec
        .target_namespace
        .as_deref()
        .filter(|n| !n.is_empty())
        .or(chart.metadata.namespace.as_deref())
}

/// The Job a `HelmChart`'s status names.
async fn job(cluster: &impl Cluster, chart: &HelmChart) -> Result<Option<Job>, PlanError> {
    let Some(name) = chart.status.as_ref().and_then(|s| s.job_name.as_deref()) else {
        return Ok(None);
    };
    Ok(cluster
        .get(&erase::<Job>(), Some(CHART_NAMESPACE), name)
        .await
        .map_err(read_error(format!("Job {name}")))?
        .and_then(|o| parse(&o).ok()))
}

/// `progress` of `chart` from its Job, or a failure when the Job is complete and the newest record
/// of the release is `failed`: with the `retry` policy the Job completes after it stored a failed
/// release [klipper-helm]. A caller that may not list Secrets gets the answer of the Job.
///
/// [klipper-helm]: https://github.com/k3s-io/klipper-helm/blob/v0.14.2-build20261207/entry
async fn helm_progress(
    cluster: &impl Cluster,
    chart: &HelmChart,
    progress: Progress,
) -> Result<Progress, PlanError> {
    let (Progress::Ready, Some(name)) = (&progress, &chart.metadata.name) else {
        return Ok(progress);
    };
    let records = cluster
        .list_metadata(
            &erase::<Secret>(),
            helm_namespace(chart),
            Some(&format!("owner=helm,name={name}")),
        )
        .await;
    match records {
        Ok(records) if failed(&records) => Ok(Progress::Failed(format!(
            "Helm could not install or upgrade the release {name}"
        ))),
        Err(error) if !error.is_refused() => Err(read_error(format!(
            "the records of the Helm release {name}"
        ))(error)),
        _ => Ok(progress),
    }
}

/// The objects of a health check: the one it names, or those its selector selects. A check of
/// a namespaced kind with no namespace reads the namespace of the component's first release.
async fn check_objects(
    cluster: &impl Cluster,
    file: &ComponentFile,
    check: &Health,
    served: &ServedResource,
) -> Result<Vec<DynamicObject>, PlanError> {
    let r = &check.resource;
    let resource = api_resource(served);
    let namespace = r.namespace.clone().or_else(|| {
        (file.declaration.releases.first()).and_then(|x| x.namespace().map(str::to_owned))
    });
    let namespace = served.namespaced.then_some(namespace).flatten();
    let what = format!("{} objects of {}", served.kind, file.id);
    if let Some(name) = &r.name {
        let found = cluster
            .get(&resource, namespace.as_deref(), name)
            .await
            .map_err(read_error(what))?;
        return Ok(found.into_iter().collect());
    }
    let objects = match cluster.list(&resource, namespace.as_deref(), None).await {
        Ok(objects) => objects,
        Err(error) if error.is_not_found() => Vec::new(),
        Err(error) => return Err(read_error(what)(error)),
    };
    let selector = r.selector.clone().unwrap_or_default();
    Ok(objects
        .into_iter()
        .filter(|o| selects(&selector, o.metadata.labels.as_ref()))
        .collect())
}

/// Whether every CRD of the step's `skipIfPresent` exists and the engine did not write it for
/// the component: the cluster already has what the release installs.
async fn already_present(cluster: &impl Cluster, step: &Step) -> Result<bool, PlanError> {
    if step.skip_if_present.is_empty() {
        return Ok(false);
    }
    for name in &step.skip_if_present {
        let found = cluster
            .get(&erase::<CustomResourceDefinition>(), None, name)
            .await
            .map_err(read_error(format!("CustomResourceDefinition {name}")))?;
        if found.is_none_or(|o| ours(&o.metadata, &step.component)) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Puts the data of the Secret that `component` wrote at `place` into `found`, the live Secret,
/// so that the plan compares the values and not the hashes the API server shows.
async fn with_our_values(
    cluster: &impl Cluster,
    place: &Place,
    component: &str,
    found: Option<&mut DynamicObject>,
) -> Result<(), PlanError> {
    if let Some(found) = found
        && let Some(namespace) = &place.namespace
        && let Some(values) = our_secret(cluster, namespace, &place.name, component).await?
        && let Value::Object(fields) = &mut found.data
    {
        let values: BTreeMap<String, ByteString> = values
            .into_iter()
            .map(|(k, v)| (k, ByteString(v)))
            .collect();
        fields.insert(
            "data".to_owned(),
            serde_json::to_value(values).unwrap_or_default(),
        );
    }
    Ok(())
}

/// Whether `found` is a CRD that Helm created from a chart's `crds/`: Helm 4 by server-side apply,
/// Helm 3 by a create that records an update. Helm never upgrades it, so the CRD release of the
/// same component writes it. It is not foreign. The apply is forced only when the engine wrote the
/// chart's `HelmChart` and no other manager owns a field of the CRD; otherwise the person takes
/// over the fields that conflict.
fn made_by_helm(kind: &str, found: &DynamicObject) -> bool {
    kind == CustomResourceDefinition::KIND
        && found
            .metadata
            .managed_fields
            .iter()
            .flatten()
            .any(|m| m.manager.as_deref() == Some(HELM_FIELD_MANAGER))
}

/// The field manager of Helm's server-side apply.
const HELM_FIELD_MANAGER: &str = "helm";

/// Whether only Helm and the engine manage the fields of `found` outside its status, so that a
/// forced apply takes fields from Helm and from no one else. The API server writes the status of
/// a CRD, under the name of its binary: `k3s` on K3s, `kube-apiserver` elsewhere.
fn only_helm_and_us(found: &DynamicObject) -> bool {
    found.metadata.managed_fields.iter().flatten().all(|m| {
        m.subresource.as_deref() == Some("status")
            || matches!(
                m.manager.as_deref(),
                Some(HELM_FIELD_MANAGER | FIELD_MANAGER)
            )
    })
}

/// Refuses a write of the CRD `new` over the live CRD `found` when it drops a version that
/// `found` lists in `status.storedVersions`: the API server holds objects at that version, and
/// someone has to migrate them first. A CRD either side of which cannot be read is not checked.
fn refuse_dropped_stored_versions(
    component: &str,
    new: &DynamicObject,
    found: Option<&DynamicObject>,
) -> Result<(), PlanError> {
    let Some(found) = found.filter(|_| kind(new) == CustomResourceDefinition::KIND) else {
        return Ok(());
    };
    let (Ok(new_crd), Ok(live)) = (
        parse::<CustomResourceDefinition>(new),
        parse::<CustomResourceDefinition>(found),
    ) else {
        return Ok(());
    };
    let versions = dropped_stored_versions(&new_crd, &live);
    if versions.is_empty() {
        return Ok(());
    }
    Err(PlanError::StoredVersionDropped {
        component: component.to_owned(),
        crd: live.metadata.name.unwrap_or_default(),
        versions,
    })
}

/// The versions in `live.status.storedVersions` that `new` does not list in `spec.versions`.
fn dropped_stored_versions(
    new: &CustomResourceDefinition,
    live: &CustomResourceDefinition,
) -> Vec<String> {
    let stored = live
        .status
        .as_ref()
        .and_then(|s| s.stored_versions.as_deref())
        .unwrap_or_default();
    stored
        .iter()
        .filter(|v| !new.spec.versions.iter().any(|n| &n.name == *v))
        .cloned()
        .collect()
}

/// The annotations that hold the version of a CRD's project. Gateway API puts its release on
/// each of its CRDs [gateway-api-versioning].
///
/// [gateway-api-versioning]: https://gateway-api.sigs.k8s.io/concepts/versioning/#version-indicator
const CRD_VERSIONS: &[&str] = &["gateway.networking.k8s.io/bundle-version"];

/// Refuses a skipped step when a CRD of its `skipIfPresent` that another installation wrote is
/// older than the step's own CRD of that name: the component needs the newer one. A CRD whose
/// version either side does not give is not compared.
async fn refuse_older_crds(cluster: &impl Cluster, step: &Step) -> Result<(), PlanError> {
    for name in &step.skip_if_present {
        let Some(needed) = step
            .objects
            .iter()
            .map(|d| &d.object)
            .find(|o| {
                kind(o) == CustomResourceDefinition::KIND && o.metadata.name.as_ref() == Some(name)
            })
            .and_then(|o| crd_version(&o.metadata))
        else {
            continue;
        };
        let found = cluster
            .get(&erase::<CustomResourceDefinition>(), None, name)
            .await
            .map_err(read_error(format!("CustomResourceDefinition {name}")))?;
        let Some(have) = found.as_ref().and_then(|o| crd_version(&o.metadata)) else {
            continue;
        };
        if let (Some(h), Some(n)) = (semver(have), semver(needed))
            && h < n
        {
            return Err(PlanError::OlderCrd {
                component: step.component.clone(),
                crd: name.clone(),
                found: have.clone(),
                needed: needed.clone(),
            });
        }
    }
    Ok(())
}

/// The version of a CRD's project, from one of [`CRD_VERSIONS`].
fn crd_version(metadata: &ObjectMeta) -> Option<&String> {
    let annotations = metadata.annotations.as_ref()?;
    CRD_VERSIONS.iter().find_map(|key| annotations.get(*key))
}

/// What kube-apiserver warns about applying `body` at `place`, from a dry run; none when it
/// refuses, which the write's own dry run reports. The dry run is forced: it writes nothing, and a
/// field that another manager owns, such as a Pod Security label `kubectl` set, would otherwise
/// fail it with a conflict and hide the warnings.
async fn dry_run_warnings(
    cluster: &impl Cluster,
    place: &Place,
    body: &DynamicObject,
) -> Vec<String> {
    cluster
        .apply(&place.resource, body, true, true)
        .await
        .map_or_else(|_refused| Vec::new(), |written| written.warnings)
}

/// Whether the engine wrote the object for `component`: its labels say so, or it has no
/// component label or other manager and the engine applied it. A controller can replace the labels
/// of what it manages, as the System Upgrade Controller does with its CRD when it starts.
fn ours(metadata: &ObjectMeta, component: &str) -> bool {
    let labels = metadata.labels.as_ref();
    let applied = || {
        metadata.managed_fields.iter().flatten().any(|m| {
            m.manager.as_deref() == Some(FIELD_MANAGER) && m.operation.as_deref() == Some("Apply")
        })
    };
    let manager = labels.and_then(|l| l.get(MANAGED_BY));
    labels.and_then(|l| l.get(COMPONENT)).map_or_else(
        || manager.is_none_or(|m| m == MANAGED_BY_ZEABUR) && applied(),
        |id| id == component && manager.is_some_and(|m| m == MANAGED_BY_ZEABUR),
    )
}

/// How far deleting `found` has come.
fn gone(kind: &str, found: Option<&DynamicObject>) -> Progress {
    match found {
        None => Progress::Ready,
        Some(o) if o.metadata.deletion_timestamp.is_some() => {
            Progress::Waiting(Awaited::of(kind, &o.metadata, Some(Reason::Terminating)))
        }
        Some(_) => Progress::Pending,
    }
}

/// The values of a step's `HelmChartConfig`; `None` when it has none or the step writes
/// something else.
fn config_values(step: &Step) -> Option<String> {
    step.objects.iter().find_map(|d| {
        if kind(&d.object) != HelmChartConfig::KIND {
            return None;
        }
        parse::<HelmChartConfig>(&d.object)
            .ok()?
            .spec
            .values_content
    })
}

/// A step's progress from its objects': pending while one still needs a write, so changed
/// values replace a failed release; else failed, else waiting, else ready.
fn combine(progress: Vec<Progress>) -> Progress {
    if progress.contains(&Progress::Pending) {
        return Progress::Pending;
    }
    let mut waiting = None;
    for p in progress {
        match p {
            Progress::Failed(why) => return Progress::Failed(why),
            Progress::Waiting(on) => {
                waiting.get_or_insert(on);
            }
            Progress::Pending | Progress::Ready => {}
        }
    }
    waiting.map_or(Progress::Ready, Progress::Waiting)
}

/// Whether a warning of a namespace's dry run says that Pods in it break the new `enforce` level.
/// kube-apiserver checks the Pods that exist against a new level and warns; it does not refuse
/// [k8s-psa-namespace].
///
/// [k8s-psa-namespace]: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces
fn breaks_level(warning: &str) -> bool {
    warning.contains("violate the new PodSecurity enforce level")
}

/// Keeps the namespace's Pod Security labels as they are found, and leaves `enforce` out when there
/// is none: Pods in the namespace break the level the component declares, and Pod Security
/// admission would refuse them once they are made again. `audit` and `warn` stay with `enforce`, as
/// another component of the namespace that needs the level declares it for every mode.
fn keep_level(desired: &mut ObjectMeta, found: &ObjectMeta) {
    let labels = desired.labels.get_or_insert_default();
    for mode in POD_SECURITY_MODES {
        match found.labels.as_ref().and_then(|l| l.get(mode)) {
            Some(level) => {
                labels.insert(mode.to_owned(), level.clone());
            }
            None if mode == Level::ENFORCE => {
                labels.remove(mode);
            }
            None => {}
        }
    }
}

/// Whether `desired` sets a label that `found` lacks or holds with another value.
fn relabels(desired: &DynamicObject, found: &DynamicObject) -> bool {
    let found = found.metadata.labels.as_ref();
    desired
        .metadata
        .labels
        .iter()
        .flatten()
        .any(|(key, value)| found.and_then(|l| l.get(key)) != Some(value))
}

/// Whether `labels` match `selector`: every `matchLabels` pair and every `matchExpressions`
/// requirement [label-selector].
///
/// [label-selector]: https://kubernetes.io/docs/concepts/overview/working-with-objects/labels/#label-selectors
fn selects(selector: &LabelSelector, labels: Option<&BTreeMap<String, String>>) -> bool {
    let get = |key: &str| labels.and_then(|l| l.get(key));
    selector.match_labels.iter().all(|(k, v)| get(k) == Some(v))
        && selector.match_expressions.iter().all(|r| {
            let value = get(&r.key);
            match r.operator {
                SelectorOperator::In => value.is_some_and(|v| r.values.contains(v)),
                SelectorOperator::NotIn => value.is_none_or(|v| !r.values.contains(v)),
                SelectorOperator::Exists => value.is_some(),
                SelectorOperator::DoesNotExist => value.is_none(),
            }
        })
}
