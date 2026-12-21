//! The component Job, which installs the releases of one component in order.
//!
//! It runs the upstream tools, `helm` for a chart and `kubectl apply --applyset --prune` for
//! inline and manifest objects, and waits for each release to be Current by kstatus.
//!
//! The engine plans the Job and the objects it reads: the release namespaces, the Secrets of the
//! component's keys, and the values Secrets of each release in the Job's namespace, one per
//! [`Layer`]. A component that contributes values to an installed chart ends its Job with the
//! upgrade of that chart, or with the `HelmChartConfig` of a chart the distribution packages. The
//! `zeabur-catalog-job` program in the Job reads its [`Spec`], writes one [`Event`] per line to
//! the Pod log and its [`Outcome`] to the termination message [termination].
//!
//! The Job has a fixed name per component, [`job_name`], so kube-apiserver refuses a second one
//! while one exists, and only one Helm process touches a component at a time.
//!
//! [termination]: https://kubernetes.io/docs/tasks/debug/debug-application/determine-reason-pod-failure/#customizing-the-termination-message

use std::collections::BTreeMap;

use k8s_openapi::api::batch::v1::{Job, JobSpec};
use k8s_openapi::api::core::v1::{
    Capabilities, Container, EmptyDirVolumeSource, EnvVar, KeyToPath, PodSecurityContext, PodSpec,
    PodTemplateSpec, ProjectedVolumeSource, ResourceRequirements, SeccompProfile, Secret,
    SecretProjection, SecurityContext, Volume, VolumeMount, VolumeProjection,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::{ByteString, Resource as _};
use kube_core::params::Preconditions;
use kube_core::{ApiResource, DynamicObject, GroupVersionKind};
use serde::{Deserialize, Serialize};
use zeabur_catalog_format::Contributions;
use zeabur_catalog_format::component::{HelmRelease, Release};
use zeabur_catalog_format::values::{Values, merge as merge_values};

use crate::cluster::{Cluster, ClusterError, Written};
use crate::inputs::Resolved;
use crate::install::{Refusal, broken};
use crate::objects::{
    CHART_NAMESPACE, COMPONENT, FIELD_MANAGER, HelmChartConfig, MANAGED_BY, MANAGED_BY_ZEABUR,
    RELEASE, SETTINGS_FIELD_MANAGER,
};
use crate::plan::Action;
use crate::snapshot::ComponentFile;
use crate::steps::{
    Desired, downloads_of, dynamic, inline_objects, mark, namespace_and_secrets, objects_of, stamp,
    yaml_values,
};

/// Where the Job mounts the values Secrets: `<component>/<release>/<layer>.yaml` for a chart
/// release and `<component>/<release>/objects.yaml` for an inline release.
pub const VALUES_DIR: &str = "/values";
/// The key of a Catalog Secret that holds a chart release's values.
pub const VALUES_KEY: &str = "values.yaml";
/// The key of a Catalog Secret that holds an inline release's objects.
pub const OBJECTS_KEY: &str = "objects.yaml";
/// How long kube-apiserver keeps a finished Job and its Pod log, in seconds: one day.
pub const TTL_SECONDS: i32 = 86_400;
/// The user the Job runs as: no user of the image, and not root.
const RUN_AS: i64 = 65_532;

/// What the caller gives the Job.
#[derive(Debug, Clone, Copy)]
pub struct JobTarget<'a> {
    /// The namespace of the Job and its values Secrets; only cluster administrators read it.
    pub namespace: &'a str,
    /// The ServiceAccount the Job runs as, bound to `cluster-admin`.
    pub service_account: &'a str,
    /// The `zeabur-catalog-job` image, by digest.
    pub image: &'a str,
}

/// The Job of one component and the objects it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentJob {
    /// The component.
    pub component: String,
    /// What to server-side apply before the Job, in order: the release namespaces, the Secrets
    /// of the component's keys and the Catalog values Secrets.
    pub objects: Vec<Desired>,
    /// The Job, created once every object is written. A finished Job of the same name is deleted
    /// first.
    pub job: Job,
    /// What the Job runs, also in its container's arguments.
    pub spec: Spec,
}

/// What the Job runs: the releases of one component, in the catalog's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    /// The component.
    pub component: String,
    /// Whether the Job installs the component or removes it.
    pub action: Action,
    /// Its `sourceDigest`, which the Job writes on the objects of manifest releases.
    pub source_digest: String,
    /// The catalog release, which the Job writes on the objects of manifest releases.
    pub catalog_version: String,
    /// The releases to install, in order.
    pub releases: Vec<ReleaseSpec>,
    /// The releases to remove after them, in order: `helm uninstall` of a chart, and for an
    /// inline or manifest release the members of its `ApplySet` and its parent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<ReleaseSpec>,
    /// The `HelmChart`s in `kube-system` that the distribution packages and whose
    /// `HelmChartConfig` the caller wrote before the Job: the Job waits until helm-controller has
    /// installed each with its config before the first removal, so a target no longer uses what
    /// the removal deletes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settle: Vec<String>,
    /// The Jobs, in the Job's own namespace, that must be Complete before the first release: the
    /// components before this one in the same install.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// Take over the fields another field manager owns (`--force-conflicts`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub force_conflicts: bool,
}

/// One release of a [`Spec`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ReleaseSpec {
    /// A Helm chart.
    Helm(ChartSpec),
    /// The objects of the catalog file, in [`OBJECTS_KEY`] of the release's Catalog Secret.
    Inline(ObjectsSpec),
    /// The objects of files at URLs.
    Manifest(ManifestSpec),
    /// The `HelmChartConfig` of a chart the distribution packages, which a contribution
    /// changes. It comes after the contributor's own releases, so helm-controller never uses
    /// values whose objects are not there yet.
    Config(ConfigSpec),
}

impl ReleaseSpec {
    /// The steps the Job runs for the release, in order.
    #[must_use]
    pub const fn steps(&self) -> &'static [Step] {
        match self {
            Self::Helm(_) => &[
                Step::Pull,
                Step::Template,
                Step::Crds,
                Step::Upgrade,
                Step::Wait,
            ],
            Self::Inline(_) => &[Step::Template, Step::Apply, Step::Wait],
            Self::Manifest(_) => &[Step::Fetch, Step::Template, Step::Apply, Step::Wait],
            Self::Config(_) => &[Step::Template, Step::Apply],
        }
    }

    /// The release's name in the component file.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Helm(r) => &r.name,
            Self::Inline(r) => &r.name,
            Self::Manifest(r) => &r.name,
            Self::Config(r) => &r.name,
        }
    }

    /// The steps the Job runs to remove the release.
    #[must_use]
    pub const fn removal_steps(&self) -> &'static [Step] {
        match self {
            Self::Helm(_) => &[Step::Uninstall],
            Self::Inline(_) | Self::Manifest(_) => &[Step::Prune],
            // The removal's plan writes the config again without the contribution.
            Self::Config(_) => &[],
        }
    }

    /// The release's namespace.
    #[must_use]
    pub fn namespace(&self) -> &str {
        match self {
            Self::Helm(r) => &r.namespace,
            Self::Inline(r) => &r.namespace,
            Self::Manifest(r) => &r.namespace,
            Self::Config(_) => CHART_NAMESPACE,
        }
    }
}

/// A chart release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartSpec {
    /// The component of the release: the Job's own, or the target of a contribution.
    pub component: String,
    /// The release's name in the component file.
    pub name: String,
    /// The Helm release name.
    pub release_name: String,
    /// The release's namespace.
    pub namespace: String,
    /// `oci://registry/path/chart`, or the chart's name in `repo`.
    pub chart: String,
    /// The HTTP chart repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The chart version.
    pub version: String,
    /// The OCI manifest digest, or the SHA-256 of the chart archive.
    pub chart_digest: String,
    /// The values files, in the order `helm upgrade -f` merges them.
    pub values: Vec<String>,
}

/// An inline release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectsSpec {
    /// The release's name in the component file.
    pub name: String,
    /// The release's namespace.
    pub namespace: String,
    /// The file of its objects.
    pub file: String,
}

/// A manifest release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestSpec {
    /// The release's name in the component file.
    pub name: String,
    /// The release's namespace.
    pub namespace: String,
    /// The files, each with the hex SHA-256 the catalog lists.
    pub files: Vec<ManifestFile>,
    /// The namespaces the plan writes with their Pod Security labels: a file's own Namespace
    /// object of one of them is left out.
    pub namespaces: Vec<String>,
}

/// The `HelmChartConfig` of a packaged chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSpec {
    /// The component of the chart: the target of a contribution.
    pub component: String,
    /// The chart's release name in the component file.
    pub name: String,
    /// The file of the `HelmChartConfig`, which the Job applies server-side as
    /// [`FIELD_MANAGER`] without an `ApplySet`: the contributor's removal writes it again.
    pub file: String,
}

/// One file of a manifest release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFile {
    /// Its URL.
    pub url: String,
    /// The hex SHA-256 the catalog lists for it.
    pub sha256: String,
}

/// A step of a release in the Job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    /// `helm pull` and the digest check.
    Pull,
    /// The download of a manifest release's files and their SHA-256 check.
    Fetch,
    /// The objects the release writes: `helm template`, or the files.
    Template,
    /// The server-side apply of a chart's `crds/` as field manager `helm`.
    Crds,
    /// `helm upgrade --install`.
    Upgrade,
    /// `kubectl apply --server-side --applyset --prune`.
    Apply,
    /// The wait until every object is Current by kstatus.
    Wait,
    /// `helm uninstall --wait`.
    Uninstall,
    /// The deletion of an `ApplySet`'s members, except namespaces and CRDs, then of its parent.
    Prune,
}

impl Step {
    /// Its name in events.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pull => "pull",
            Self::Fetch => "fetch",
            Self::Template => "template",
            Self::Crds => "crds",
            Self::Upgrade => "upgrade",
            Self::Apply => "apply",
            Self::Wait => "wait",
            Self::Uninstall => "uninstall",
            Self::Prune => "prune",
        }
    }
}

/// An object a release writes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectRef {
    /// Its `apiVersion`.
    pub api_version: String,
    /// Its kind.
    pub kind: String,
    /// Its namespace; `None` for a cluster-scoped object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// Its name.
    pub name: String,
}

impl std::fmt::Display for ObjectRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.namespace {
            Some(namespace) => write!(f, "{} {namespace}/{}", self.kind, self.name),
            None => write!(f, "{} {}", self.kind, self.name),
        }
    }
}

/// One line of the Job's Pod log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum Event {
    /// A step started.
    Started {
        /// The release.
        release: String,
        /// The step.
        step: Step,
        /// When, RFC 3339.
        time: String,
    },
    /// A step finished.
    Done {
        /// The release.
        release: String,
        /// The step.
        step: Step,
        /// When, RFC 3339.
        time: String,
    },
    /// A step failed, and the Job stops.
    Error {
        /// The release.
        release: String,
        /// The step.
        step: Step,
        /// When, RFC 3339.
        time: String,
        /// Why.
        message: String,
    },
    /// A line of `helm` or `kubectl` output.
    Message {
        /// The release.
        release: String,
        /// The step.
        step: Step,
        /// The line.
        message: String,
    },
    /// The objects a release writes.
    Objects {
        /// The release.
        release: String,
        /// The objects.
        objects: Vec<ObjectRef>,
    },
    /// An object that is not Current yet, and why; again whenever the reason changes.
    Waiting {
        /// The release.
        release: String,
        /// The object.
        object: ObjectRef,
        /// Why it is not Current.
        message: String,
    },
    /// A Job of [`Spec::after`] that is not Complete yet; again whenever the reason changes.
    Blocked {
        /// The Job.
        job: String,
        /// Why it is not Complete.
        message: String,
    },
}

/// The Job's result, in its termination message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "camelCase")]
pub enum Outcome {
    /// Every release is installed and Current.
    Done,
    /// A step failed.
    Failed {
        /// The release.
        release: String,
        /// The step.
        step: Step,
        /// Why: the last lines of the tool's output, or the object that failed.
        message: String,
    },
    /// A write would change fields another field manager owns. A take-over runs the Job again
    /// with `--force-conflicts`.
    Conflicts {
        /// The release.
        release: String,
        /// The step.
        step: Step,
        /// The fields.
        conflicts: Vec<Conflict>,
    },
    /// A Job of [`Spec::after`] failed or is gone, so no release started.
    Blocked {
        /// The Job.
        job: String,
        /// Why.
        message: String,
    },
}

/// A field of an object that another field manager owns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    /// The object, when the tool names it: Helm does, `kubectl apply` does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<ObjectRef>,
    /// The field, as kube-apiserver names it (`.spec.replicas`).
    pub field: String,
    /// The field manager that owns it.
    pub manager: String,
}

/// The conflicts in the output of `helm upgrade` or `kubectl apply --server-side`.
///
/// Both print kube-apiserver's apply error: `conflict with "<manager>": <field>`, or
/// `conflicts with "<manager>":` and one `- <field>` line per field, with an optional
/// ` using <apiVersion>` after the manager. Helm 4 names the object first:
/// `conflict occurred while applying object <namespace>/<name> <apiVersion>, Kind=<kind>:`.
#[must_use]
pub fn conflicts(output: &str) -> Vec<Conflict> {
    const HELM_OBJECT: &str = "conflict occurred while applying object ";
    let mut found = Vec::new();
    let mut object = None;
    let mut listing: Option<String> = None;
    for line in output.lines() {
        if let Some(field) = line.trim().strip_prefix("- ")
            && let Some(manager) = &listing
        {
            found.push(Conflict {
                object: object.clone(),
                field: field.to_owned(),
                manager: manager.clone(),
            });
            continue;
        }
        listing = None;
        if let Some((_, rest)) = line.split_once(HELM_OBJECT) {
            object = helm_object(rest);
        }
        let mut rest = line;
        while let Some(at) = rest.find(" with \"") {
            let before = rest.get(..at).unwrap_or_default();
            rest = rest.get(at + " with \"".len()..).unwrap_or_default();
            if !(before.ends_with("conflict") || before.ends_with("conflicts")) {
                continue;
            }
            let Some((manager, after)) = rest.split_once('"') else {
                break;
            };
            let Some((_, field)) = after.split_once(':') else {
                break;
            };
            let field = field.trim();
            if field.is_empty() {
                listing = Some(manager.to_owned());
            } else {
                found.push(Conflict {
                    object: object.clone(),
                    field: field.to_owned(),
                    manager: manager.to_owned(),
                });
            }
            rest = after;
        }
    }
    found
}

/// The object of Helm's `<namespace>/<name> <apiVersion>, Kind=<kind>:`.
fn helm_object(text: &str) -> Option<ObjectRef> {
    let (id, rest) = text.split_once(' ')?;
    let (api_version, rest) = rest.split_once(", Kind=")?;
    let (kind, _) = rest.split_once(':')?;
    let (namespace, name) = match id.split_once('/') {
        Some((namespace, name)) if !namespace.is_empty() => (Some(namespace.to_owned()), name),
        Some((_, name)) => (None, name),
        None => (None, id),
    };
    Some(ObjectRef {
        api_version: api_version.to_owned(),
        kind: kind.to_owned(),
        namespace,
        name: name.to_owned(),
    })
}

/// The fixed name of a component's Job.
#[must_use]
pub fn job_name(component: &str) -> String {
    format!("component-{component}")
}

/// The name of the Catalog values Secret of a release.
#[must_use]
pub fn catalog_secret_name(component: &str, release: &str) -> String {
    Layer::Catalog.secret_name(component, release)
}

/// A values layer of a chart release, in the order `helm upgrade -f` merges them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// The catalog's values with the person's settings and what other components contribute;
    /// Zeabur writes it.
    Catalog,
    /// What a person sets with `kubectl`; Zeabur never writes it.
    Overrides,
}

impl Layer {
    /// Every layer, in merge order.
    pub const ALL: [Self; 2] = [Self::Catalog, Self::Overrides];

    const fn name(self) -> &'static str {
        match self {
            Self::Catalog => "catalog",
            Self::Overrides => "overrides",
        }
    }

    /// The name of the layer's Secret of `component`'s `release`, in the Job's namespace.
    #[must_use]
    pub fn secret_name(self, component: &str, release: &str) -> String {
        format!("{component}-{release}-{}", self.name())
    }

    /// The name of the layer's Secret that the Job of `job` mounts for `component`'s `release`.
    /// A contributor's Job reads the target's Catalog layer from a Secret of its own: a target
    /// Job that runs before it never reads values whose objects are not there yet.
    #[must_use]
    pub fn mounted_secret_name(self, job: &str, component: &str, release: &str) -> String {
        if self == Self::Catalog && job != component {
            format!("{}-{component}-{release}-catalog", job_name(job))
        } else {
            self.secret_name(component, release)
        }
    }

    /// The file of the layer of `component`'s `release` in the Job.
    #[must_use]
    pub fn path(self, component: &str, release: &str) -> String {
        format!("{VALUES_DIR}/{component}/{release}/{}.yaml", self.name())
    }
}

/// The name of an inline or manifest release's `ApplySet` parent Secret, in the release's
/// namespace.
#[must_use]
pub fn applyset_name(component: &str, release: &str) -> String {
    format!("applyset-{component}-{release}")
}

/// The Job of `file` and the objects it reads, with the person's settings and the Secret keys in
/// `inputs` and the values `contributions` adds to its chart releases.
///
/// Each namespace gets `namespace_labels` too.
///
/// # Errors
///
/// A release does not read, or the catalog lists no digest for a file.
pub fn component_job(
    file: &ComponentFile,
    catalog_version: &str,
    inputs: &Resolved,
    contributions: &Contributions,
    namespace_labels: &BTreeMap<String, String>,
    target: &JobTarget<'_>,
) -> Result<ComponentJob, Refusal> {
    let broken = broken(&file.id);
    let mut objects = namespace_and_secrets(file, catalog_version, inputs, namespace_labels)?;
    let namespaces: Vec<String> = (file.declaration.releases.iter())
        .filter_map(|r| r.namespace().map(str::to_owned))
        .collect();
    let mut releases = Vec::new();
    for release in &file.declaration.releases {
        let (name, data, spec) = match release {
            Release::Helm(chart) => {
                let (catalog, spec) = chart_release(
                    &file.id,
                    &file.id,
                    chart,
                    (inputs.releases.iter())
                        .find(|r| r.release == chart.name)
                        .map(|r| &r.layer),
                    contributions,
                    target,
                )?;
                objects.push(catalog);
                releases.push(spec);
                continue;
            }
            Release::Inline(inline) => {
                let mut documents = Vec::new();
                for mut object in inline_objects(file, inline, inputs).map_err(broken)? {
                    mark(&mut object.metadata, file, &inline.name, catalog_version);
                    documents
                        .push(serde_saphyr::to_string(&object).map_err(|e| broken(e.to_string()))?);
                }
                (
                    &inline.name,
                    (OBJECTS_KEY, documents.join("---\n")),
                    ReleaseSpec::Inline(ObjectsSpec {
                        name: inline.name.clone(),
                        namespace: inline.namespace.clone(),
                        file: format!("{VALUES_DIR}/{}/{}/{OBJECTS_KEY}", file.id, inline.name),
                    }),
                )
            }
            Release::Manifest(manifest) => {
                releases.push(ReleaseSpec::Manifest(ManifestSpec {
                    name: manifest.name.clone(),
                    namespace: manifest.namespace.clone(),
                    files: downloads_of(&file.id, manifest)?
                        .into_iter()
                        .map(|d| ManifestFile {
                            url: d.url,
                            sha256: d.sha256,
                        })
                        .collect(),
                    namespaces: namespaces.clone(),
                }));
                continue;
            }
            Release::Unknown => {
                return Err(broken(
                    "it has a release of a type this version does not know".to_owned(),
                ));
            }
        };
        objects.push(Desired {
            object: dynamic(&catalog_secret(&file.id, name, target.namespace, data))
                .map_err(broken)?,
            namespace: target.namespace.to_owned(),
            field_manager: FIELD_MANAGER,
        });
        releases.push(spec);
    }
    let spec = Spec {
        component: file.id.clone(),
        source_digest: file.source_digest.clone(),
        action: Action::Install,
        catalog_version: catalog_version.to_owned(),
        releases,
        remove: Vec::new(),
        settle: Vec::new(),
        after: Vec::new(),
        force_conflicts: false,
    };
    let job = job(&spec, target).map_err(broken)?;
    Ok(ComponentJob {
        component: file.id.clone(),
        objects,
        job,
        spec,
    })
}

/// The objects of a manifest release's files, `texts`, as one YAML stream for `kubectl apply`:
/// without a Namespace object that the plan writes, and labelled and annotated like the objects
/// the engine writes.
///
/// # Errors
///
/// A file is not a YAML stream of objects with a kind and a name.
pub fn manifest_objects(
    spec: &Spec,
    release: &ManifestSpec,
    texts: &[String],
) -> Result<String, String> {
    let mut documents = Vec::new();
    for text in texts {
        for mut object in objects_of(text)? {
            let namespace = object.types.as_ref().is_some_and(|t| t.kind == "Namespace");
            if namespace
                && release
                    .namespaces
                    .iter()
                    .any(|n| object.metadata.name.as_deref() == Some(n))
            {
                continue;
            }
            stamp(
                &mut object.metadata,
                &spec.component,
                &release.name,
                &spec.source_digest,
                &spec.catalog_version,
            );
            documents.push(serde_saphyr::to_string(&object).map_err(|e| e.to_string())?);
        }
    }
    Ok(documents.join("---\n"))
}

/// The objects of a YAML stream, such as `helm template` writes.
///
/// # Errors
///
/// The text is not a YAML stream of objects with a kind and a name.
pub fn object_refs(text: &str) -> Result<Vec<ObjectRef>, String> {
    Ok(objects_of(text)?
        .into_iter()
        .filter_map(|o| {
            let types = o.types?;
            Some(ObjectRef {
                api_version: types.api_version,
                kind: types.kind,
                namespace: o.metadata.namespace,
                name: o.metadata.name?,
            })
        })
        .collect())
}

/// What [`start`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// The Job of the component still runs, to install or to remove it: nothing was written.
    /// The caller waits until it finishes and plans again.
    Running(Action),
    /// The Job was written.
    Written(Written),
}

/// Starts `planned`, unless its Job still runs.
///
/// The Job is the component's lock. It deletes the finished Job of the same name with its `uid`
/// as the precondition, so of two callers only one goes on, and writes the new Job suspended.
/// Only then it writes the objects (namespaces first, each dry-run before it is written), and
/// at last lets the Job run. When an object fails, it deletes the suspended Job by its `uid`, so
/// the component is not locked. With `force_conflicts`, the Job takes over the fields another
/// field manager owns.
///
/// # Errors
///
/// A read, a write or its dry run fails. A Job that is still being deleted fails the write with
/// `409 Conflict`; the caller starts again.
pub async fn start(
    cluster: &impl Cluster,
    planned: &ComponentJob,
    force_conflicts: bool,
) -> Result<Started, ClusterError> {
    let jobs = ApiResource::erase::<Job>(&());
    let namespace = planned.job.metadata.namespace.as_deref();
    let name = planned.job.metadata.name.as_deref().unwrap_or_default();
    // Another caller can replace the finished Job between the read and the delete: read again.
    while let Some(object) = cluster.get(&jobs, namespace, name).await? {
        let job: Job = serde_json::to_value(&object)
            .and_then(serde_json::from_value)
            .map_err(|e| ClusterError::Decode(e.to_string()))?;
        if !finished(&job) {
            return Ok(Started::Running(running_action(&job)?));
        }
        let preconditions = Preconditions {
            uid: object.metadata.uid,
            resource_version: None,
        };
        match cluster
            .delete(&jobs, namespace, name, &preconditions, false)
            .await
        {
            Ok(_) => break,
            Err(e) if e.is_not_found() || e.is_conflict() => {}
            Err(e) => return Err(e),
        }
    }
    let mut job = planned.job.clone();
    if force_conflicts {
        let spec = Spec {
            force_conflicts,
            ..planned.spec.clone()
        };
        let argument =
            serde_json::to_string(&spec).map_err(|e| ClusterError::Decode(e.to_string()))?;
        if let Some(container) = job
            .spec
            .as_mut()
            .and_then(|s| s.template.spec.as_mut())
            .and_then(|s| s.containers.first_mut())
        {
            container.args = Some(vec![argument]);
        }
    }
    let suspended = job_object(&job, true)?;
    cluster.apply(&jobs, &suspended, false, true).await?;
    let locked = cluster.apply(&jobs, &suspended, false, false).await?;
    if let Err(error) = write_objects(cluster, &planned.objects).await {
        let preconditions = Preconditions {
            uid: locked.uid,
            resource_version: None,
        };
        cluster
            .delete(&jobs, namespace, name, &preconditions, false)
            .await?;
        return Err(error);
    }
    Ok(Started::Written(
        cluster
            .apply(&jobs, &job_object(&job, false)?, false, false)
            .await?,
    ))
}

/// Writes `objects`, namespaces first, each group dry-run before it is written.
async fn write_objects(cluster: &impl Cluster, objects: &[Desired]) -> Result<(), ClusterError> {
    let (namespaces, rest): (Vec<&Desired>, Vec<&Desired>) = objects.iter().partition(|d| {
        d.object
            .types
            .as_ref()
            .is_some_and(|t| t.kind == "Namespace")
    });
    for group in <[_; 2]>::from((namespaces, rest)) {
        for dry_run in [true, false] {
            for desired in &group {
                let (resource, object) = placed(desired)?;
                if desired.field_manager == SETTINGS_FIELD_MANAGER {
                    cluster.apply_settings(&resource, &object, dry_run).await?;
                } else {
                    cluster.apply(&resource, &object, false, dry_run).await?;
                }
            }
        }
    }
    Ok(())
}

/// The action of a Job that runs, from the [`Spec`] in its container's argument.
fn running_action(job: &Job) -> Result<Action, ClusterError> {
    let argument = job
        .spec
        .as_ref()
        .and_then(|s| s.template.spec.as_ref())
        .and_then(|s| s.containers.first())
        .and_then(|c| c.args.as_ref()?.first())
        .ok_or_else(|| ClusterError::Decode("the component Job has no argument".to_owned()))?;
    serde_json::from_str::<Spec>(argument)
        .map(|spec| spec.action)
        .map_err(|e| ClusterError::Decode(format!("the argument of the component Job: {e}")))
}

/// `job` as an object to apply, suspended or not.
fn job_object(job: &Job, suspend: bool) -> Result<DynamicObject, ClusterError> {
    let mut job = job.clone();
    if let Some(spec) = job.spec.as_mut() {
        spec.suspend = Some(suspend);
    }
    serde_json::to_value(&job)
        .and_then(serde_json::from_value)
        .map_err(|e| ClusterError::Decode(e.to_string()))
}

/// The Job has a `Complete` or `Failed` condition that is `True`.
fn finished(job: &Job) -> bool {
    job.status
        .as_ref()
        .and_then(|s| s.conditions.as_ref())
        .is_some_and(|conditions| {
            conditions
                .iter()
                .any(|c| matches!(c.type_.as_str(), "Complete" | "Failed") && c.status == "True")
        })
}

/// The resource of `desired` and the object with its namespace.
fn placed(desired: &Desired) -> Result<(ApiResource, DynamicObject), ClusterError> {
    let types = desired
        .object
        .types
        .as_ref()
        .ok_or_else(|| ClusterError::Decode("an object without a kind".to_owned()))?;
    let gvk = GroupVersionKind::try_from(types).map_err(|e| ClusterError::Decode(e.to_string()))?;
    let resource = ApiResource::from_gvk(&gvk);
    let mut object = desired.object.clone();
    if types.kind != "Namespace" && object.metadata.namespace.is_none() {
        object.metadata.namespace = Some(desired.namespace.clone());
    }
    Ok((resource, object))
}

/// The Catalog Secret and the spec of `chart`, a release of `component`: its values with the
/// person's layer, `settings`, over them and the values `contributions` add.
fn chart_release(
    job: &str,
    component: &str,
    chart: &HelmRelease,
    settings: Option<&Values>,
    contributions: &Contributions,
    target: &JobTarget<'_>,
) -> Result<(Desired, ReleaseSpec), Refusal> {
    let broken = broken(component);
    let mut values = chart.values.clone();
    if let Some(layer) = settings {
        merge_values(&mut values, layer.clone());
    }
    merge_values(&mut values, contributions.to(component, &chart.name));
    let mut catalog = values_secret(
        component,
        &chart.name,
        Layer::Catalog,
        target.namespace,
        &values,
    )?;
    if job != component {
        catalog.metadata.name =
            Some(Layer::Catalog.mounted_secret_name(job, component, &chart.name));
        // The contributor's removal deletes it with its own values Secrets.
        if let Some(labels) = catalog.metadata.labels.as_mut() {
            labels.insert(COMPONENT.to_owned(), job.to_owned());
        }
    }
    Ok((
        Desired {
            object: dynamic(&catalog).map_err(broken)?,
            namespace: target.namespace.to_owned(),
            field_manager: FIELD_MANAGER,
        },
        ReleaseSpec::Helm(ChartSpec {
            component: component.to_owned(),
            name: chart.name.clone(),
            release_name: chart.helm_name().to_owned(),
            namespace: chart.namespace.clone(),
            chart: chart.chart.clone(),
            repo: chart.repo.clone(),
            version: chart.version.clone(),
            chart_digest: chart.chart_digest.clone(),
            values: Layer::ALL
                .iter()
                .map(|layer| layer.path(component, &chart.name))
                .collect(),
        }),
    ))
}

/// The Job that removes `file`'s releases in reverse order. It reads no values Secrets and the
/// plan writes nothing before it.
///
/// # Errors
///
/// A release of a type this version does not know.
pub(crate) fn removal_job(
    file: &ComponentFile,
    catalog_version: &str,
    target: &JobTarget<'_>,
    ours: impl Fn(&HelmRelease) -> bool,
) -> Result<ComponentJob, Refusal> {
    let broken = broken(&file.id);
    let mut remove = Vec::new();
    for release in file.declaration.releases.iter().rev() {
        remove.push(match release {
            Release::Helm(chart) if !ours(chart) => continue,
            Release::Helm(chart) => {
                chart_release(
                    &file.id,
                    &file.id,
                    chart,
                    None,
                    &Contributions::default(),
                    target,
                )?
                .1
            }
            Release::Inline(inline) => ReleaseSpec::Inline(ObjectsSpec {
                name: inline.name.clone(),
                namespace: inline.namespace.clone(),
                file: String::new(),
            }),
            Release::Manifest(manifest) => ReleaseSpec::Manifest(ManifestSpec {
                name: manifest.name.clone(),
                namespace: manifest.namespace.clone(),
                files: Vec::new(),
                namespaces: Vec::new(),
            }),
            Release::Unknown => {
                return Err(broken(
                    "it has a release of a type this version does not know".to_owned(),
                ));
            }
        });
    }
    let spec = Spec {
        component: file.id.clone(),
        source_digest: file.source_digest.clone(),
        action: Action::Remove,
        catalog_version: catalog_version.to_owned(),
        releases: Vec::new(),
        remove,
        settle: Vec::new(),
        after: Vec::new(),
        force_conflicts: false,
    };
    Ok(ComponentJob {
        component: file.id.clone(),
        objects: Vec::new(),
        job: job(&spec, target).map_err(broken)?,
        spec,
    })
}

/// Adds to `planned` the upgrade of `release` of `file`, a chart release that `planned`'s
/// component contributes to, with the person's layer, `settings`, and all of `contributions`:
/// the Job ends with it.
///
/// # Errors
///
/// `file` has no chart release `release`, or it does not read.
pub(crate) fn upgrade_contributed(
    planned: &mut ComponentJob,
    file: &ComponentFile,
    release: &str,
    settings: Option<&Values>,
    contributions: &Contributions,
    target: &JobTarget<'_>,
) -> Result<(), Refusal> {
    let Some(chart) = file
        .declaration
        .releases
        .iter()
        .filter_map(Release::helm)
        .find(|c| c.name == release)
    else {
        return Err(broken(&file.id)(format!(
            "it has no chart release {release}"
        )));
    };
    let (catalog, spec) = chart_release(
        &planned.component,
        &file.id,
        chart,
        settings,
        contributions,
        target,
    )?;
    planned.objects.push(catalog);
    planned.spec.releases.push(spec);
    planned.job = job(&planned.spec, target).map_err(broken(&planned.component))?;
    Ok(())
}

/// Adds to `planned` the `objects` that write `release` of `component`, a chart the distribution
/// packages that `planned`'s component contributes to. Its prerequisites come before the Job,
/// and the Job ends with its `HelmChartConfig`.
///
/// # Errors
///
/// An object does not serialize.
pub(crate) fn configure_packaged<'d>(
    planned: &mut ComponentJob,
    component: &str,
    release: &str,
    objects: impl Iterator<Item = &'d Desired>,
    target: &JobTarget<'_>,
) -> Result<(), Refusal> {
    let broken = broken(&planned.component);
    let mut configs = Vec::new();
    for desired in objects {
        if desired.object.types.as_ref().map(|t| t.kind.as_str()) == Some(HelmChartConfig::KIND) {
            configs
                .push(serde_saphyr::to_string(&desired.object).map_err(|e| broken(e.to_string()))?);
        } else {
            planned.objects.push(desired.clone());
        }
    }
    if configs.is_empty() {
        return Ok(());
    }
    let text = configs.join("---\n");
    let mut secret = catalog_secret(component, release, target.namespace, (OBJECTS_KEY, text));
    secret.metadata.name =
        Some(Layer::Catalog.mounted_secret_name(&planned.component, component, release));
    // The contributor's removal deletes it with its own values Secrets.
    if let Some(labels) = secret.metadata.labels.as_mut() {
        labels.insert(COMPONENT.to_owned(), planned.component.clone());
    }
    planned.objects.push(Desired {
        object: dynamic(&secret).map_err(broken)?,
        namespace: target.namespace.to_owned(),
        field_manager: FIELD_MANAGER,
    });
    planned.spec.releases.push(ReleaseSpec::Config(ConfigSpec {
        component: component.to_owned(),
        name: release.to_owned(),
        file: format!("{VALUES_DIR}/{component}/{release}/{OBJECTS_KEY}"),
    }));
    planned.job = job(&planned.spec, target).map_err(broken)?;
    Ok(())
}

fn labels(component: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        (MANAGED_BY.to_owned(), MANAGED_BY_ZEABUR.to_owned()),
        (COMPONENT.to_owned(), component.to_owned()),
    ])
}

fn catalog_secret(component: &str, release: &str, namespace: &str, data: (&str, String)) -> Secret {
    let mut labels = labels(component);
    labels.insert(RELEASE.to_owned(), release.to_owned());
    Secret {
        metadata: ObjectMeta {
            name: Some(catalog_secret_name(component, release)),
            namespace: Some(namespace.to_owned()),
            labels: Some(labels),
            ..ObjectMeta::default()
        },
        data: Some(BTreeMap::from([(
            data.0.to_owned(),
            ByteString(data.1.into_bytes()),
        )])),
        ..Secret::default()
    }
}

/// The Secret of `layer` of a chart release, with `values` under [`VALUES_KEY`].
fn values_secret(
    component: &str,
    release: &str,
    layer: Layer,
    namespace: &str,
    values: &Values,
) -> Result<Secret, Refusal> {
    let text = yaml_values(values).map_err(broken(component))?;
    let mut secret = catalog_secret(component, release, namespace, (VALUES_KEY, text));
    secret.metadata.name = Some(layer.secret_name(component, release));
    Ok(secret)
}

/// The key `key` of the Secret `name` at `path`, a file under [`VALUES_DIR`].
fn projection(name: String, key: &str, path: &str, optional: bool) -> VolumeProjection {
    VolumeProjection {
        secret: Some(SecretProjection {
            name,
            items: Some(vec![KeyToPath {
                key: key.to_owned(),
                path: path
                    .strip_prefix(VALUES_DIR)
                    .unwrap_or(path)
                    .trim_start_matches('/')
                    .to_owned(),
                mode: None,
            }]),
            optional: Some(optional),
        }),
        ..VolumeProjection::default()
    }
}

/// The Job that runs `spec`: no retry, since a failed Job runs again as a whole, and a Pod that
/// meets the restricted Pod Security Standard.
pub(crate) fn job(spec: &Spec, target: &JobTarget<'_>) -> Result<Job, String> {
    let argument = serde_json::to_string(spec).map_err(|e| e.to_string())?;
    let mut sources = Vec::new();
    for release in &spec.releases {
        match release {
            ReleaseSpec::Helm(chart) => {
                for layer in Layer::ALL {
                    sources.push(projection(
                        layer.mounted_secret_name(&spec.component, &chart.component, &chart.name),
                        VALUES_KEY,
                        &layer.path(&chart.component, &chart.name),
                        layer != Layer::Catalog,
                    ));
                }
            }
            ReleaseSpec::Inline(inline) => sources.push(projection(
                catalog_secret_name(&spec.component, &inline.name),
                OBJECTS_KEY,
                &inline.file,
                false,
            )),
            ReleaseSpec::Config(config) => sources.push(projection(
                Layer::Catalog.mounted_secret_name(
                    &spec.component,
                    &config.component,
                    &config.name,
                ),
                OBJECTS_KEY,
                &config.file,
                false,
            )),
            ReleaseSpec::Manifest(_) => {}
        }
    }
    let labels = labels(&spec.component);
    Ok(Job {
        metadata: ObjectMeta {
            name: Some(job_name(&spec.component)),
            namespace: Some(target.namespace.to_owned()),
            labels: Some(labels.clone()),
            ..ObjectMeta::default()
        },
        spec: Some(JobSpec {
            backoff_limit: Some(0),
            ttl_seconds_after_finished: Some(TTL_SECONDS),
            template: PodTemplateSpec {
                metadata: Some(ObjectMeta {
                    labels: Some(labels),
                    ..ObjectMeta::default()
                }),
                spec: Some(PodSpec {
                    restart_policy: Some("Never".to_owned()),
                    service_account_name: Some(target.service_account.to_owned()),
                    // The ServiceAccount may turn the token off for every other Pod.
                    automount_service_account_token: Some(true),
                    security_context: Some(PodSecurityContext {
                        run_as_non_root: Some(true),
                        run_as_user: Some(RUN_AS),
                        run_as_group: Some(RUN_AS),
                        seccomp_profile: Some(SeccompProfile {
                            type_: "RuntimeDefault".to_owned(),
                            localhost_profile: None,
                        }),
                        ..PodSecurityContext::default()
                    }),
                    containers: vec![container(target.image, argument)],
                    volumes: Some(vec![
                        Volume {
                            name: "values".to_owned(),
                            projected: Some(ProjectedVolumeSource {
                                sources: Some(sources),
                                default_mode: None,
                            }),
                            ..Volume::default()
                        },
                        Volume {
                            name: "tmp".to_owned(),
                            empty_dir: Some(EmptyDirVolumeSource::default()),
                            ..Volume::default()
                        },
                    ]),
                    ..PodSpec::default()
                }),
            },
            ..JobSpec::default()
        }),
        status: None,
    })
}

/// The container of the Job, with `spec` as its argument.
fn container(image: &str, argument: String) -> Container {
    Container {
        name: "job".to_owned(),
        image: Some(image.to_owned()),
        args: Some(vec![argument]),
        // Helm and kubectl keep their caches under HOME.
        env: Some(vec![EnvVar {
            name: "HOME".to_owned(),
            value: Some("/tmp".to_owned()),
            value_from: None,
        }]),
        resources: Some(ResourceRequirements {
            requests: Some(BTreeMap::from([
                ("cpu".to_owned(), Quantity("50m".to_owned())),
                ("memory".to_owned(), Quantity("128Mi".to_owned())),
            ])),
            limits: Some(BTreeMap::from([(
                "memory".to_owned(),
                Quantity("512Mi".to_owned()),
            )])),
            ..ResourceRequirements::default()
        }),
        security_context: Some(SecurityContext {
            allow_privilege_escalation: Some(false),
            read_only_root_filesystem: Some(true),
            capabilities: Some(Capabilities {
                drop: Some(vec!["ALL".to_owned()]),
                add: None,
            }),
            ..SecurityContext::default()
        }),
        volume_mounts: Some(vec![
            VolumeMount {
                name: "values".to_owned(),
                mount_path: VALUES_DIR.to_owned(),
                read_only: Some(true),
                ..VolumeMount::default()
            },
            VolumeMount {
                name: "tmp".to_owned(),
                mount_path: "/tmp".to_owned(),
                ..VolumeMount::default()
            },
        ]),
        ..Container::default()
    }
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::core::v1::Namespace;
    use kube_core::Status;
    use serde_json::json;

    use super::*;
    use crate::cluster::fake::{self, FakeCluster, ready};
    use crate::install::fixture::snapshot;

    const TARGET: JobTarget<'static> = JobTarget {
        namespace: "zeabur-components",
        service_account: "zeabur-component-job",
        image: "ghcr.io/zeabur-oss/catalog-job@sha256:0123",
    };

    fn cert_manager() -> ComponentJob {
        let snapshot = snapshot();
        component_job(
            &snapshot.components["cert-manager"],
            "0.7.18",
            &Resolved::default(),
            &Contributions::default(),
            &BTreeMap::new(),
            &TARGET,
        )
        .unwrap()
    }

    fn job_with(condition: Option<&str>) -> DynamicObject {
        let mut job = cert_manager().job;
        job.status = condition.map(|c| k8s_openapi::api::batch::v1::JobStatus {
            conditions: Some(vec![k8s_openapi::api::batch::v1::JobCondition {
                type_: c.to_owned(),
                status: "True".to_owned(),
                ..Default::default()
            }]),
            ..Default::default()
        });
        serde_json::from_value(serde_json::to_value(job).unwrap()).unwrap()
    }

    /// Each write the cluster got, as `(kind, name, dry_run)`.
    fn sent(cluster: &FakeCluster) -> Vec<(String, String, bool)> {
        (cluster.writes().into_iter())
            .map(|w| (w.kind, w.name, w.dry_run))
            .collect()
    }

    #[test]
    fn a_running_job_is_left_alone_and_nothing_is_written() {
        let cluster = FakeCluster::new("v1.36.5+k3s1", Vec::new());
        let namespaces = ApiResource::erase::<Namespace>(&());
        cluster.put(
            &namespaces,
            DynamicObject::new("zeabur-components", &namespaces),
        );
        cluster.put(&ApiResource::erase::<Job>(&()), job_with(None));
        let mut removal = cert_manager();
        removal.spec.action = Action::Remove;
        let started = ready(start(&cluster, &removal, false)).unwrap();
        assert_eq!(started, Started::Running(Action::Install));
        assert_eq!(sent(&cluster), []);
    }

    #[test]
    fn a_job_whose_objects_fail_is_deleted_so_the_component_is_not_locked() {
        let cluster = FakeCluster::new("v1.36.5+k3s1", Vec::new());
        let namespaces = ApiResource::erase::<Namespace>(&());
        cluster.put(
            &namespaces,
            DynamicObject::new("zeabur-components", &namespaces),
        );
        let refusal = Status::failure("denied by policy", "Invalid").with_code(422);
        cluster.fail_apply(&namespaces, None, "cert-manager", refusal.clone());
        let started = ready(start(&cluster, &cert_manager(), false));
        assert_eq!(started, Err(refusal.into()));
        let jobs = ApiResource::erase::<Job>(&());
        assert_eq!(
            cluster.object(&jobs, Some("zeabur-components"), "component-cert-manager"),
            None
        );
    }

    #[test]
    fn a_finished_job_is_deleted_by_its_uid_and_written_suspended_before_the_objects() {
        let cluster = FakeCluster::new("v1.36.5+k3s1", Vec::new());
        let jobs = ApiResource::erase::<Job>(&());
        let namespaces = ApiResource::erase::<Namespace>(&());
        cluster.put(
            &namespaces,
            DynamicObject::new("zeabur-components", &namespaces),
        );
        let old = cluster.put(&jobs, job_with(Some("Failed")));
        let started = ready(start(&cluster, &cert_manager(), true)).unwrap();
        assert!(matches!(started, Started::Written(_)), "{started:?}");
        let writes = sent(&cluster);
        let real: Vec<(&str, &str)> = writes
            .iter()
            .filter(|(_, _, dry_run)| !dry_run)
            .map(|(kind, name, _)| (kind.as_str(), name.as_str()))
            .collect();
        assert_eq!(
            real[..3],
            [
                ("Job", "component-cert-manager"),
                ("Job", "component-cert-manager"),
                ("Namespace", "cert-manager")
            ]
        );
        assert_eq!(real.last(), Some(&("Job", "component-cert-manager")));
        let deleted = cluster
            .writes()
            .into_iter()
            .find(|w| w.op == fake::Op::Delete)
            .unwrap();
        assert_eq!(deleted.name, "component-cert-manager");
        let new = cluster
            .object(&jobs, Some("zeabur-components"), "component-cert-manager")
            .unwrap();
        assert_ne!(new.metadata.uid, old.metadata.uid);
        let new: Job = serde_json::from_value(serde_json::to_value(new).unwrap()).unwrap();
        let new = new.spec.unwrap();
        assert_eq!(new.suspend, Some(false));
        let argument = &new.template.spec.unwrap().containers[0]
            .args
            .clone()
            .unwrap()[0];
        let spec: Spec = serde_json::from_str(argument).unwrap();
        assert!(spec.force_conflicts);
    }

    fn secret(job: &ComponentJob, name: &str) -> Secret {
        let object = job
            .objects
            .iter()
            .find(|d| d.object.metadata.name.as_deref() == Some(name))
            .unwrap();
        serde_json::from_value(serde_json::to_value(&object.object).unwrap()).unwrap()
    }

    fn text(secret: &Secret, key: &str) -> String {
        String::from_utf8(secret.data.as_ref().unwrap()[key].0.clone()).unwrap()
    }

    #[test]
    fn the_job_runs_the_spec_of_its_first_argument_as_the_callers_service_account() {
        let planned = cert_manager();
        let job = &planned.job;
        assert_eq!(job.metadata.name.as_deref(), Some("component-cert-manager"));
        assert_eq!(job.metadata.namespace.as_deref(), Some("zeabur-components"));
        assert_eq!(
            job.metadata.labels.as_ref().unwrap()[COMPONENT],
            "cert-manager"
        );
        let pod = job.spec.as_ref().unwrap().template.spec.as_ref().unwrap();
        assert_eq!(
            pod.service_account_name.as_deref(),
            Some("zeabur-component-job")
        );
        assert_eq!(pod.automount_service_account_token, Some(true));
        let container = &pod.containers[0];
        assert_eq!(container.image.as_deref(), Some(TARGET.image));
        let spec: Spec = serde_json::from_str(&container.args.as_ref().unwrap()[0]).unwrap();
        assert_eq!(spec, planned.spec);
        assert_eq!(
            spec.releases,
            [
                ReleaseSpec::Helm(ChartSpec {
                    component: "cert-manager".to_owned(),
                    name: "cert-manager".to_owned(),
                    release_name: "cert-manager".to_owned(),
                    namespace: "cert-manager".to_owned(),
                    chart: "oci://quay.io/jetstack/charts/cert-manager".to_owned(),
                    repo: None,
                    version: "v1.21.3".to_owned(),
                    chart_digest:
                        "sha256:e482675aec32862d323a9218293ff7de81192337998615e4378c56498473f240"
                            .to_owned(),
                    values: vec![
                        "/values/cert-manager/cert-manager/catalog.yaml".to_owned(),
                        "/values/cert-manager/cert-manager/overrides.yaml".to_owned(),
                    ],
                }),
                ReleaseSpec::Inline(ObjectsSpec {
                    name: "issuers".to_owned(),
                    namespace: "cert-manager".to_owned(),
                    file: "/values/cert-manager/issuers/objects.yaml".to_owned(),
                }),
            ]
        );
    }

    #[test]
    fn the_pod_meets_the_restricted_pod_security_standard() {
        let planned = cert_manager();
        let template = planned.job.spec.unwrap().template;
        let refusal = crate::pod_security::check(
            zeabur_catalog_format::common::PodSecurity::Restricted,
            &template.metadata.unwrap_or_default(),
            &template.spec.unwrap(),
        );
        assert_eq!(refusal, None);
    }

    #[test]
    fn each_file_of_the_spec_is_a_key_of_a_values_secret_the_job_mounts() {
        let planned = cert_manager();
        let pod = planned.job.spec.clone().unwrap().template.spec.unwrap();
        let mounted: Vec<String> = pod.volumes.unwrap()[0]
            .projected
            .as_ref()
            .unwrap()
            .sources
            .as_ref()
            .unwrap()
            .iter()
            .flat_map(|s| {
                let projection = s.secret.as_ref().unwrap();
                let items = projection.items.as_ref().unwrap();
                if projection.optional == Some(false) {
                    let data = secret(&planned, &projection.name).data.unwrap();
                    assert!(items.iter().all(|i| data.contains_key(&i.key)));
                }
                items
                    .iter()
                    .map(|i| format!("{VALUES_DIR}/{}", i.path))
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(
            mounted,
            [
                "/values/cert-manager/cert-manager/catalog.yaml",
                "/values/cert-manager/cert-manager/overrides.yaml",
                "/values/cert-manager/issuers/objects.yaml"
            ]
        );
    }

    #[test]
    fn the_catalog_secrets_hold_the_chart_values_and_the_marked_inline_objects() {
        let planned = cert_manager();
        let values = text(
            &secret(&planned, "cert-manager-cert-manager-catalog"),
            VALUES_KEY,
        );
        assert!(
            values.contains("enableCertificateOwnerRef: true"),
            "{values}"
        );
        let objects = text(
            &secret(&planned, "cert-manager-issuers-catalog"),
            OBJECTS_KEY,
        );
        let objects = objects_of(&objects).unwrap();
        let names: Vec<_> = objects
            .iter()
            .filter_map(|o| o.metadata.name.as_deref())
            .collect();
        assert_eq!(names, ["letsencrypt-staging", "letsencrypt"]);
        assert!(objects.iter().all(|o| {
            let labels = o.metadata.labels.as_ref().unwrap();
            labels[COMPONENT] == "cert-manager" && labels[RELEASE] == "issuers"
        }));
    }

    #[test]
    fn the_namespace_comes_before_the_secrets_the_job_reads() {
        let planned = cert_manager();
        let order: Vec<(&str, &str)> = planned
            .objects
            .iter()
            .map(|d| {
                (
                    d.object.types.as_ref().unwrap().kind.as_str(),
                    d.object.metadata.name.as_deref().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            order,
            [
                ("Namespace", "cert-manager"),
                ("Secret", "cert-manager-cert-manager-catalog"),
                ("Secret", "cert-manager-issuers-catalog"),
            ]
        );
    }

    #[test]
    fn a_manifest_release_leaves_out_the_namespace_the_plan_writes_and_marks_the_rest() {
        let spec = Spec {
            component: "system-upgrade-controller".to_owned(),
            action: Action::Install,
            source_digest: "h1:abc".to_owned(),
            catalog_version: "0.7.18".to_owned(),
            releases: Vec::new(),
            remove: Vec::new(),
            settle: Vec::new(),
            after: Vec::new(),
            force_conflicts: false,
        };
        let release = ManifestSpec {
            name: "controller".to_owned(),
            namespace: "system-upgrade".to_owned(),
            files: Vec::new(),
            namespaces: vec!["system-upgrade".to_owned()],
        };
        let file = "apiVersion: v1\nkind: Namespace\nmetadata:\n  name: system-upgrade\n---\n\
                    apiVersion: v1\nkind: ServiceAccount\nmetadata:\n  name: suc\n";
        let out = manifest_objects(&spec, &release, &[file.to_owned()]).unwrap();
        let objects = objects_of(&out).unwrap();
        let names: Vec<_> = objects
            .iter()
            .filter_map(|o| o.metadata.name.as_deref())
            .collect();
        assert_eq!(names, ["suc"]);
        let metadata = &objects[0].metadata;
        assert_eq!(
            metadata.labels.as_ref().unwrap()[COMPONENT],
            "system-upgrade-controller"
        );
        assert_eq!(
            metadata.annotations.as_ref().unwrap()[crate::objects::SOURCE_DIGEST],
            "h1:abc"
        );
    }

    #[test]
    fn events_and_outcomes_have_the_shape_readers_parse() {
        let event = Event::Started {
            release: "cert-manager".to_owned(),
            step: Step::Upgrade,
            time: "2026-12-21T00:00:00Z".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({"event": "started", "release": "cert-manager", "step": "upgrade",
                   "time": "2026-12-21T00:00:00Z"})
        );
        let outcome = Outcome::Conflicts {
            release: "issuers".to_owned(),
            step: Step::Apply,
            conflicts: vec![Conflict {
                object: Some(ObjectRef {
                    api_version: "cert-manager.io/v1".to_owned(),
                    kind: "ClusterIssuer".to_owned(),
                    namespace: None,
                    name: "letsencrypt".to_owned(),
                }),
                field: ".spec.acme.email".to_owned(),
                manager: "kubectl-edit".to_owned(),
            }],
        };
        assert_eq!(
            serde_json::to_value(&outcome).unwrap(),
            json!({"result": "conflicts", "release": "issuers", "step": "apply",
                   "conflicts": [{"object": {"apiVersion": "cert-manager.io/v1",
                                             "kind": "ClusterIssuer", "name": "letsencrypt"},
                                  "field": ".spec.acme.email", "manager": "kubectl-edit"}]})
        );
        assert_eq!(
            serde_json::from_value::<Outcome>(json!({"result": "done"})).unwrap(),
            Outcome::Done
        );
    }

    #[test]
    fn conflicts_are_read_from_the_words_of_helm_and_kubectl() {
        let helm = "Error: UPGRADE FAILED: conflict occurred while applying object \
                    cert-manager/cert-manager apps/v1, Kind=Deployment: Apply failed with 1 \
                    conflict: conflict with \"person\": .spec.replicas";
        assert_eq!(
            conflicts(helm),
            [Conflict {
                object: Some(ObjectRef {
                    api_version: "apps/v1".to_owned(),
                    kind: "Deployment".to_owned(),
                    namespace: Some("cert-manager".to_owned()),
                    name: "cert-manager".to_owned(),
                }),
                field: ".spec.replicas".to_owned(),
                manager: "person".to_owned(),
            }]
        );
        let kubectl = "error: Apply failed with 3 conflicts: conflicts with \"person\" using cert-manager.io/v1:
- .spec.acme.solvers
- .spec.acme.email
conflict with \"kubectl\": .metadata.labels.team
Please review the fields above--they currently have other managers.";
        let unnamed = |manager: &str, field: &str| Conflict {
            object: None,
            field: field.to_owned(),
            manager: manager.to_owned(),
        };
        assert_eq!(
            conflicts(kubectl),
            [
                unnamed("person", ".spec.acme.solvers"),
                unnamed("person", ".spec.acme.email"),
                unnamed("kubectl", ".metadata.labels.team"),
            ]
        );
        assert_eq!(conflicts("Error: context deadline exceeded"), []);
    }
}
