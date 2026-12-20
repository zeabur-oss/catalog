//! The plan of an install or a removal of one component on one cluster.
//!
//! The plan has each step's writes and how far the step has come, and each component's health
//! checks. It reads the cluster through [`Cluster`] and the [`Facts`] of [`crate::facts::facts`],
//! and writes nothing but the dry runs that ask kube-apiserver for its warnings.
//!
//! An install is the steps of [`install::install`], which the preview shows. The component Jobs
//! of [`World::component_jobs`] write them: a release often needs the one before it
//! (cert-manager's `ClusterIssuers` need its CRDs), so each Job runs its releases in order.
//! A component's health checks run once its steps are ready, and the next component's steps wait
//! for them: a chart can need the webhook of an operator installed before it. While they wait,
//! the plan is [`Plan::held`]. Steps of the same component do not wait for its checks. A release
//! with `skipIfPresent` is left out when every CRD it lists exists and the engine did not write
//! it.
//!
//! A component that adds values to another's release writes that release again, as
//! [`install`] describes. The engine never changes a `HelmChartConfig` it did not write: the
//! plan warns, with the values to add, and leaves it as it is.
//!
//! A removal first writes again the releases the component added values to, then deletes, in
//! reverse order, the objects the engine wrote, except namespaces and CRDs: deleting a
//! `HelmChart` makes helm-controller uninstall its release, and what the catalog lists as
//! `leftovers` stays. Deleting a CRD deletes every object of its kind, including ones a person or
//! another component made, so the CRDs the engine wrote are added to the leftovers, along with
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
use k8s_openapi::api::core::v1::{Namespace, PersistentVolume, Secret};
use k8s_openapi::api::networking::v1::{IPAddress, ServiceCIDR};
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use k8s_openapi::{ByteString, Resource as _};
use kube_core::params::Preconditions;
use kube_core::{ApiResource, DynamicObject};
use serde_json::{Map, Value};
use zeabur_catalog_format::common::{Distribution, Generate};
use zeabur_catalog_format::component::{
    Health, HelmRelease, LabelSelector, Release, SelectorOperator,
};

use crate::cluster::{Cluster, ClusterError};
use crate::detect::{detect, distribution};
use crate::facts::Facts;
use crate::inputs::{
    Inputs, Resolved, ServiceAddresses, Settings, Values, input_secrets, lookup, secret_key,
};
use crate::install::{self, Install, PackagedChart, Refusal, Target, Warning};
use crate::installed::{InstallSource, semver, written};
use crate::job::{
    self as component, ComponentJob, JobTarget, Layer, ReleaseSpec, VALUES_KEY, component_job,
    job_name, upgrade_contributed,
};
use crate::objects::{
    CHART_NAMESPACE, COMPONENT, FIELD_MANAGER, HelmChart, HelmChartConfig, INPUTS, MANAGED_BY,
    MANAGED_BY_ZEABUR, SETTINGS_FIELD_MANAGER, ServedResource,
};
use crate::pod_security::Level;
use crate::progress::{
    Progress, chart_progress, check_progress, component_object_progress, config_progress,
    health_resource, timeout_seconds,
};
use crate::snapshot::{ComponentFile, Snapshot, needed_by};
use crate::steps::{
    Desired, Download, Manifests, Step, downloads, input_holders, removal_steps_of,
};

mod holds;
#[cfg(test)]
mod tests;

pub use holds::{HoldsError, holds, lacks};

/// Install or remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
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
    /// CRD the engine wrote as `customresourcedefinitions/<name>`.
    pub leftovers: Vec<String>,
    /// Every step and check is ready.
    pub done: bool,
    /// The next step waits for the health checks of a component before it, so the caller writes
    /// nothing yet.
    pub held: bool,
    /// The first required Secret key without a value, or release whose values fail its
    /// `settings`: the caller writes nothing while there is one.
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
    /// A Helm release of the component's chart exists, and no `HelmChart` of the engine made
    /// it: removing the chart would uninstall someone else's release.
    #[error("{0} is already installed, and not by the engine")]
    ReleaseElsewhere(String),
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
            Action::Install => {
                (self.install(cluster, request, None, random).await).map(|(plan, _)| plan)
            }
            Action::Remove => self.remove(cluster, request).await,
        }
    }

    /// The component Jobs of the install `request`, one per component in install order, with the
    /// objects each reads: the components it needs that the cluster lacks, then the one asked
    /// for. Each Job waits for the Jobs before it ([`crate::job::Spec::after`]), so the caller
    /// starts them all at once. A release left out by
    /// `skipIfPresent` is not in its Job.
    ///
    /// # Errors
    ///
    /// A refusal of [`World::plan`], a required Secret key without a value or values that fail a
    /// release's `settings`, and a read of the cluster that fails.
    pub async fn component_jobs(
        &self,
        cluster: &impl Cluster,
        request: &Request<'_>,
        target: &JobTarget<'_>,
        random: &mut (impl FnMut(&mut [u8]) -> Result<(), String> + Send),
    ) -> Result<Vec<ComponentJob>, PlanError> {
        let (plan, steps) = self
            .install(cluster, request, Some(target.namespace), random)
            .await?;
        if let Some(refusal) = plan.missing {
            return Err(refusal.into());
        }
        // A step the plan leaves out, a config someone else owns, is not written.
        let steps: Vec<Step> = (steps.into_iter())
            .filter(|s| {
                (plan.steps.iter()).any(|p| p.component == s.component && p.release == s.release)
            })
            .collect();
        let (components, settings, secrets) = (plan.components, plan.settings, plan.secrets);
        let version = &self.snapshot.index.catalog.version;
        let mut earlier: BTreeSet<String> = self
            .written
            .iter()
            .filter(|c| !components.contains(c))
            .cloned()
            .collect();
        let mut jobs = Vec::new();
        for (i, id) in components.iter().enumerate() {
            let Some(file) = self.snapshot.components.get(id) else {
                continue;
            };
            let mut file = file.clone();
            file.declaration.releases.retain(|r| {
                steps.iter().any(|s| {
                    s.component == *id
                        && Some(s.release.as_str()) == r.name()
                        && s.objects.iter().any(|d| kind(&d.object) != Namespace::KIND)
                })
            });
            let inputs = Resolved {
                releases: (settings.iter())
                    .filter(|r| r.component == *id)
                    .cloned()
                    .collect(),
                secrets: (secrets.iter())
                    .filter(|s| s.component == *id)
                    .cloned()
                    .collect(),
            };
            let mut planned = component_job(
                &file,
                version,
                &inputs,
                &install::contributions_of(self.snapshot, &earlier),
                self.namespace_labels,
                target,
            )?;
            planned.spec.after = jobs
                .iter()
                .map(|j: &ComponentJob| job_name(&j.component))
                .collect();
            planned.spec.skip_acme_registration = !self.acme_registration;
            planned.job = component::job(&planned.spec, target).map_err(install::broken(id))?;
            earlier.insert(id.clone());
            for c in &file.declaration.contributes {
                let to = &c.target.component;
                // A target installed later takes the values in its own Job, and a later
                // contributor upgrades it once for all.
                let later = components.get(i + 1..).unwrap_or_default();
                let again = |o: &String| {
                    self.snapshot.components.get(o).is_some_and(|f| {
                        f.declaration
                            .contributes
                            .iter()
                            .any(|x| x.target == c.target)
                    })
                };
                if later.iter().any(|o| o == to || again(o)) {
                    continue;
                }
                if let Some(target_file) = self.snapshot.components.get(to)
                    && earlier.contains(to)
                {
                    upgrade_contributed(
                        &mut planned,
                        target_file,
                        &c.target.release,
                        &install::contributions_of(self.snapshot, &earlier),
                        target,
                    )?;
                } else {
                    // A chart the distribution packages takes the values in its HelmChartConfig.
                    planned.objects.extend(
                        steps
                            .iter()
                            .filter(|s| s.component == *to)
                            .flat_map(|s| s.objects.iter().cloned()),
                    );
                }
            }
            self.adopt(cluster, &mut planned, &jobs, target).await?;
            keep_planned_levels(&mut planned.objects, &plan.steps);
            jobs.push(planned);
        }
        Ok(jobs)
    }

    /// The Job that removes `request`'s component: it first upgrades each installed chart the
    /// component contributes to without its values, then removes its releases in reverse order.
    /// A chart the distribution packages gets its `HelmChartConfig` without them, written before
    /// the Job. Namespaces and CRDs stay; the Job ends by deleting the component's values
    /// Secrets.
    ///
    /// # Errors
    ///
    /// An unknown component, one another installed component needs, and a read of the cluster
    /// that fails.
    pub async fn component_removal_job(
        &self,
        cluster: &impl Cluster,
        request: &Request<'_>,
        target: &JobTarget<'_>,
    ) -> Result<ComponentJob, PlanError> {
        let id = request.component;
        let file = self
            .snapshot
            .components
            .get(id)
            .ok_or_else(|| Refusal::Unknown(id.to_owned()))?;
        self.refuse_needed(id)?;
        self.still_used(cluster, file).await?;
        let written = written(&self.facts.cluster);
        // A removal that stopped after it retired the HelmChart leaves the config to retire. A
        // config of a chart the distribution packages has the distribution's HelmChart.
        let mut configs = BTreeSet::new();
        for chart in file.declaration.releases.iter().filter_map(Release::helm) {
            let name = chart.helm_name();
            if self.config_values(cluster, id, name).await?.is_some()
                && !chart_exists(cluster, name).await?
            {
                configs.insert(name);
            }
        }
        let ours = |chart: &HelmRelease| {
            let name = chart.helm_name();
            configs.contains(name)
                || [
                    format!("{CHART_NAMESPACE}/{name}"),
                    format!("{}/{name}", chart.namespace),
                ]
                .iter()
                .any(|key| written.get(key).is_some_and(|c| c == id))
        };
        let mut planned =
            component::removal_job(file, &self.snapshot.index.catalog.version, target, ours)?;
        let targets = self.targets(&[id.to_owned()]);
        let (kept, unmigrated) = self.kept(cluster, &targets, Some(target.namespace)).await?;
        let packaged = self.packaged_targets(cluster, &targets).await?;
        let inputs = Inputs {
            given: &Values::new(),
            kept: &kept,
            addresses: None,
            unmigrated: &unmigrated,
        };
        let install_target = Target {
            packaged: &packaged,
            ..self.target()
        };
        let rest: BTreeSet<String> = self.written.iter().filter(|c| *c != id).cloned().collect();
        let contributions = install::contributions_of(self.snapshot, &rest);
        let rewrites = install::without(
            self.snapshot,
            id,
            &install_target,
            request.manifests,
            inputs,
        )?;
        for c in &file.declaration.contributes {
            let to = &c.target.component;
            match self.snapshot.components.get(to) {
                Some(target_file) if self.written.contains(to) => upgrade_contributed(
                    &mut planned,
                    target_file,
                    &c.target.release,
                    &contributions,
                    target,
                )?,
                _ => {
                    for desired in (rewrites.iter())
                        .filter(|s| s.component == *to)
                        .flat_map(|s| s.objects.iter())
                    {
                        if kind(&desired.object) == HelmChartConfig::KIND
                            && let Some(name) = &desired.object.metadata.name
                        {
                            planned.spec.settle.push(name.clone());
                        }
                        planned.objects.push(desired.clone());
                    }
                }
            }
        }
        if !planned.spec.settle.is_empty() {
            planned.job = component::job(&planned.spec, target).map_err(install::broken(id))?;
        }
        self.adopt(cluster, &mut planned, &[], target).await?;
        Ok(planned)
    }

    /// The `spec.values` of the `HelmChartConfig` `name` the engine wrote for `component`, split
    /// into the person's layer and the rest; `None` when there is none.
    async fn config_values(
        &self,
        cluster: &impl Cluster,
        component: &str,
        name: &str,
    ) -> Result<Option<(Map<String, Value>, Map<String, Value>)>, PlanError> {
        let found = cluster
            .get(&erase::<HelmChartConfig>(), Some(CHART_NAMESPACE), name)
            .await
            .map_err(read_error(format!("HelmChartConfig {name}")))?
            .filter(|o| ours(&o.metadata, component));
        Ok(found.map(|f| holds::split_config_values(&f)).transpose()?)
    }

    /// Makes each chart release of `planned` with a `HelmChart` or `HelmChartConfig` the engine
    /// wrote retire them in the Job, [`crate::job::ChartSpec::helm_chart`]. While the `HelmChart`
    /// is there, what someone else set in the config goes into the release's Overrides Secret,
    /// and for a contributed target what the person set goes into its Person Secret; once it is
    /// gone, an earlier Job wrote them. A Person Secret that one of the `earlier` Jobs of the
    /// same plan writes holds the newer settings.
    async fn adopt(
        &self,
        cluster: &impl Cluster,
        planned: &mut ComponentJob,
        earlier: &[ComponentJob],
        target: &JobTarget<'_>,
    ) -> Result<(), PlanError> {
        let written = written(&self.facts.cluster);
        let mut adopted = false;
        for release in planned
            .spec
            .releases
            .iter_mut()
            .chain(&mut planned.spec.remove)
        {
            let ReleaseSpec::Helm(chart) = release else {
                continue;
            };
            let name = chart.release_name.clone();
            let chart_ours =
                written.get(&format!("{CHART_NAMESPACE}/{name}")) == Some(&chart.component);
            let config = self.config_values(cluster, &chart.component, &name).await?;
            if !chart_ours && (config.is_none() || chart_exists(cluster, &name).await?) {
                continue;
            }
            chart.helm_chart = Some(name);
            adopted = true;
            let Some((person, overrides)) = config.filter(|_| chart_ours) else {
                continue;
            };
            // The Job's own component gets its person's layer from the plan's settings, and a
            // Person Secret an earlier Job wrote holds newer settings than the config.
            let person_secret = Layer::Person.secret_name(&chart.component, &chart.name);
            let in_plan = (earlier.iter().flat_map(|j| &j.objects))
                .any(|d| d.object.metadata.name.as_deref() == Some(person_secret.as_str()));
            let keep_person = chart.component == planned.component
                || in_plan
                || cluster
                    .get(&erase::<Secret>(), Some(target.namespace), &person_secret)
                    .await
                    .map_err(read_error(format!("Secret {person_secret}")))?
                    .is_some();
            for (layer, values) in [(Layer::Person, person), (Layer::Overrides, overrides)] {
                if values.is_empty() || (layer == Layer::Person && keep_person) {
                    continue;
                }
                planned.objects.push(component::values_secret_object(
                    &chart.component,
                    &chart.name,
                    layer,
                    target.namespace,
                    &values,
                )?);
            }
        }
        if adopted {
            planned.job = component::job(&planned.spec, target)
                .map_err(install::broken(&planned.component))?;
        }
        Ok(())
    }

    /// Refuses the removal of `id` while another installed component needs it.
    fn refuse_needed(&self, id: &str) -> Result<(), PlanError> {
        let installed: BTreeSet<String> = self.running.union(&self.written).cloned().collect();
        let needing = needed_by(self.snapshot, id, &installed);
        if needing.is_empty() {
            return Ok(());
        }
        Err(PlanError::NeededBy {
            component: id.to_owned(),
            needing: needing.into_iter().map(str::to_owned).collect(),
        })
    }

    /// What earlier installs of `components` wrote: the Person Secret of each chart release in
    /// `job_namespace`, else the person's part of its `HelmChartConfig`, the [`INPUTS`] of each
    /// inline release, and the keys of each Secret, where the engine wrote them for the component.
    /// A release whose layer the plan writes again goes into the second set, as
    /// `component/release`: one the caller's [`Moved`] changes, and one a Job reads from a Person
    /// Secret that is not there yet.
    async fn kept(
        &self,
        cluster: &impl Cluster,
        components: &[String],
        job_namespace: Option<&str>,
    ) -> Result<(Values, BTreeSet<String>), PlanError> {
        let mut kept = Values::new();
        let mut unmigrated = BTreeSet::new();
        for id in components {
            let Some(file) = self.snapshot.components.get(id) else {
                continue;
            };
            let mut settings = Settings::default();
            for release in file.declaration.releases.iter().filter_map(Release::helm) {
                let name = release.helm_name();
                let person = match job_namespace {
                    Some(at) => {
                        let secret = Layer::Person.secret_name(id, &release.name);
                        our_secret(cluster, at, &secret, id)
                            .await?
                            .and_then(|mut data| data.remove(VALUES_KEY))
                            .map(|text| serde_saphyr::from_slice::<Map<String, Value>>(&text))
                            .transpose()
                            .map_err(|e| PlanError::from(install::broken(id)(e.to_string())))?
                    }
                    None => None,
                };
                let mut layer = if let Some(layer) = person {
                    layer
                } else {
                    let (layer, _) =
                        (self.config_values(cluster, id, name).await?).unwrap_or_default();
                    // A Job reads the layer from the Person Secret, which this plan writes.
                    if job_namespace.is_some() && !layer.is_empty() {
                        unmigrated.insert(format!("{id}/{}", release.name));
                    }
                    layer
                };
                let chart = find::<HelmChart>(cluster, Some(CHART_NAMESPACE), name, id).await?;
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
            for secret in &file.declaration.secrets {
                let at = &secret.secret_ref;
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
                    settings.secrets.insert(secret_key(secret), value);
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
        let has = |values: &Values, id: &str, release: &str, path: &str| {
            values
                .get(id)
                .and_then(|s| s.releases.get(release))
                .and_then(|layer| lookup(layer, path))
                .is_some_and(|v| !v.is_null() && v.as_str() != Some(""))
        };
        let needed = order.iter().any(|id| {
            self.snapshot.components.get(id).is_some_and(|file| {
                let mut releases = file.declaration.releases.iter().filter_map(Release::helm);
                releases.any(|r| {
                    r.generated.iter().any(|g| {
                        g.generate == Generate::ClusterIp
                            && !has(given, id, &r.name, &g.path)
                            && !has(kept, id, &r.name, &g.path)
                    })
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

    /// The install plan of `request`, and the steps it checked. With `job_namespace`, the person's
    /// layers are read from the Person Secrets of the component Jobs there, which need no
    /// `HelmChartConfig`.
    async fn install(
        &self,
        cluster: &impl Cluster,
        request: &Request<'_>,
        job_namespace: Option<&str>,
        random: &mut (impl FnMut(&mut [u8]) -> Result<(), String> + Send),
    ) -> Result<(Plan, Vec<Step>), PlanError> {
        let id = request.component;
        self.refuse_installed_elsewhere(id)?;
        let (install, unmigrated) = self
            .engine_install(cluster, request, job_namespace, random)
            .await?;
        if job_namespace.is_none() {
            self.refuse_without_config_values(&install)?;
        }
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
        let plan = Plan {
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
        };
        Ok((plan, install.steps))
    }

    /// Refuses a Helm release of the same name that the engine did not make: removing the chart
    /// would uninstall someone else's release. `charts` are the steps, as `(component, release)`,
    /// whose `HelmChart` the engine wrote; a release a component Job installed carries the
    /// component's labels. Each release is checked on its own, as a component can have one
    /// release from the engine and another from `helm`.
    fn refuse_releases_elsewhere(
        &self,
        steps: &[Step],
        charts: &BTreeSet<(String, String)>,
    ) -> Result<(), PlanError> {
        let written = written(&self.facts.cluster);
        let labelled = |step: &Step, r: &HelmRelease| {
            [CHART_NAMESPACE, r.namespace.as_str()]
                .iter()
                .any(|ns| written.get(&format!("{ns}/{}", r.helm_name())) == Some(&step.component))
        };
        let elsewhere = steps.iter().find(|step| {
            let Some(file) = self.snapshot.components.get(&step.component) else {
                return false;
            };
            config_values(step).is_none()
                && !charts.contains(&(step.component.clone(), step.release.clone()))
                && file
                    .declaration
                    .releases
                    .iter()
                    .filter_map(Release::helm)
                    .any(|r| {
                        r.name == step.release
                            && !labelled(step, r)
                            && self.facts.cluster.helm_releases.contains(&format!(
                                "{}/{}",
                                r.namespace,
                                r.helm_name()
                            ))
                    })
        });
        elsewhere.map_or(Ok(()), |step| {
            Err(PlanError::ReleaseElsewhere(step.component.clone()))
        })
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
            let write_op = op(desired, take_over.contains(&place));
            let mut found = read(cluster, &place).await?;
            if kind == Secret::KIND
                && let Some(found) = found.as_mut()
                && let Some(namespace) = &place.namespace
                && let Some(values) =
                    our_secret(cluster, namespace, &place.name, &step.component).await?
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
                } else {
                    foreign.get_or_insert_with(|| format!("{kind} {}", place.name));
                }
            }
            let again = later
                .iter()
                .flat_map(|s| &s.objects)
                .rev()
                .find(|d| self.place(d).as_ref() == Some(&place));
            let pending = match &found {
                Some(_) if moved && kind == HelmChart::KIND => true,
                Some(found) => lacks(&body, again.map(|d| &d.object), found)?,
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
        self.refuse_needed(id)?;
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
                if place.resource.kind == CustomResourceDefinition::KIND {
                    if found.is_some() {
                        leftovers.push(format!(
                            "{}/{}",
                            CustomResourceDefinition::URL_PATH_SEGMENT,
                            place.name
                        ));
                    }
                    continue;
                }
                ours_found |= found.is_some();
                progress.push(gone(found.as_ref()));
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
    /// releases whose layer the caller moved. A step whose `skipIfPresent` CRDs the cluster has
    /// keeps only its namespaces: the engine writes each namespace in the first release that
    /// uses it, and later releases need it.
    async fn engine_install(
        &self,
        cluster: &impl Cluster,
        request: &Request<'_>,
        job_namespace: Option<&str>,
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
        let (kept, unmigrated) = self.kept(cluster, &written, job_namespace).await?;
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
            if skipped(cluster, step).await? {
                refuse_older_crds(cluster, step).await?;
                step.objects.retain(|d| kind(&d.object) == Namespace::KIND);
            }
        }
        install.steps.retain(|s| !s.objects.is_empty());
        Ok((install, unmigrated))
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
        let (kept, unmigrated) = self.kept(cluster, &targets, None).await?;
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
        let rewrites = install::without(self.snapshot, id, &target, manifests, inputs)?;
        let mut planned_steps: Vec<Planned> = Vec::new();
        let mut emptied = Vec::new();
        for mut step in rewrites {
            if skipped(cluster, &step).await? {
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
            return Ok(config_progress(&found.metadata, &chart, job.as_ref()));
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
        Ok(chart_progress(&chart, job.as_ref()))
    }

    /// The health checks of `component`, read as after its releases are ready: what a caller
    /// waits for once the component's Job is Complete.
    ///
    /// # Errors
    ///
    /// A read of the cluster fails.
    pub async fn health(
        &self,
        cluster: &impl Cluster,
        component: &str,
    ) -> Result<Vec<Check>, PlanError> {
        match self.snapshot.components.get(component) {
            Some(file) => self.checks(cluster, file, true).await,
            None => Ok(Vec::new()),
        }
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
                None if ready => Progress::Waiting,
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
async fn skipped(cluster: &impl Cluster, step: &Step) -> Result<bool, PlanError> {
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
/// component label and the engine applied it. A controller can replace the labels of what it
/// manages, as the System Upgrade Controller does with its CRD when it starts.
fn ours(metadata: &ObjectMeta, component: &str) -> bool {
    let labels = metadata.labels.as_ref();
    let applied = || {
        metadata.managed_fields.iter().flatten().any(|m| {
            m.manager.as_deref() == Some(FIELD_MANAGER) && m.operation.as_deref() == Some("Apply")
        })
    };
    labels
        .and_then(|l| l.get(COMPONENT))
        .map_or_else(applied, |c| {
            c == component
                && labels
                    .and_then(|l| l.get(MANAGED_BY))
                    .is_some_and(|m| m == MANAGED_BY_ZEABUR)
        })
}

/// Whether the `HelmChart` `name` is on the cluster, whoever wrote it.
async fn chart_exists(cluster: &impl Cluster, name: &str) -> Result<bool, PlanError> {
    let found = cluster
        .get(&erase::<HelmChart>(), Some(CHART_NAMESPACE), name)
        .await
        .map_err(read_error(format!("HelmChart {name}")))?;
    Ok(found.is_some())
}

/// How far deleting `found` has come.
const fn gone(found: Option<&DynamicObject>) -> Progress {
    match found {
        None => Progress::Ready,
        Some(o) if o.metadata.deletion_timestamp.is_some() => Progress::Waiting,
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
    let mut waiting = false;
    for p in progress {
        match p {
            Progress::Failed(why) => return Progress::Failed(why),
            Progress::Waiting => waiting = true,
            Progress::Pending | Progress::Ready => {}
        }
    }
    if waiting {
        Progress::Waiting
    } else {
        Progress::Ready
    }
}

/// Whether a warning of a namespace's dry run says that Pods in it break the new `enforce` level.
/// kube-apiserver checks the Pods that exist against a new level and warns; it does not refuse
/// [k8s-psa-namespace].
///
/// [k8s-psa-namespace]: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces
fn breaks_level(warning: &str) -> bool {
    warning.contains("violate the new PodSecurity enforce level")
}

/// Gives each namespace in `objects` the labels the plan's `steps` write: a namespace whose Pods
/// break the level the component declares keeps its level.
fn keep_planned_levels(objects: &mut [Desired], steps: &[StepPlan]) {
    for desired in objects
        .iter_mut()
        .filter(|d| kind(&d.object) == Namespace::KIND)
    {
        let planned = (steps.iter().flat_map(|s| &s.writes)).find(|w| {
            kind(&w.object) == Namespace::KIND
                && w.object.metadata.name == desired.object.metadata.name
        });
        if let Some(planned) = planned {
            desired
                .object
                .metadata
                .labels
                .clone_from(&planned.object.metadata.labels);
        }
    }
}

/// Keeps the namespace's `enforce` label as it is found, or leaves it out when there is none:
/// Pods in the namespace break the level the component declares, and Pod Security admission would
/// refuse them once they are made again.
fn keep_level(desired: &mut ObjectMeta, found: &ObjectMeta) {
    let current = found.labels.as_ref().and_then(|l| l.get(Level::ENFORCE));
    let labels = desired.labels.get_or_insert_default();
    match current {
        Some(level) => {
            labels.insert(Level::ENFORCE.to_owned(), level.clone());
        }
        None => {
            labels.remove(Level::ENFORCE);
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
