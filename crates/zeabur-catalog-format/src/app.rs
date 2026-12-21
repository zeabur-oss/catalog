//! `apps/<id>/app.yaml` [app-format]: one schema for what a project member installs into a
//! project and what a cluster administrator installs into the cluster.
//!
//! The `scope` is the one essential difference. A `project` app goes into a namespace that the
//! installer picks and can be installed many times. A `cluster` app goes into the namespaces its
//! releases name, once, and may hold cluster-scoped objects. [`problems`] holds the rules of each
//! scope.
//!
//! [app-format]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/app-format.mdx

use std::collections::BTreeMap;
use std::fmt;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::{
    ApiVersion, Architecture, Distribution, Generate, LicenseUrls, Locales, Reference, Summary,
};
use crate::component::{Contribution, Detection, Health, Provides, Resources};
use crate::input::{Input, Patch, ValueProblem, ValueType};
use crate::placement::Placement;
use crate::problem::{FieldPath, Problems};
use crate::template::{Group, Risk};
use crate::values::Values;

/// The `kind` of an app file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AppKind {
    /// `App`.
    App,
}

/// Where an app installs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Into a project namespace that the installer picks, any number of times. Zeabur shows it as
    /// a template.
    Project,
    /// Into the namespaces its releases name, once per cluster. Zeabur shows it as a component.
    Cluster,
    /// A scope this reader does not know. An app with it is not offered.
    #[serde(other)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Unknown,
}

impl Scope {
    /// The name the files use (`project`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Cluster => "cluster",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One upstream project, installed into a project or into the cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct App {
    /// `catalog.zeabur.com/v4`.
    pub api_version: ApiVersion,
    /// `App`.
    pub kind: AppKind,
    /// Its name, summary, licence and links.
    pub metadata: Metadata,
    /// Where it installs.
    pub scope: Scope,
    /// The apps or capabilities the cluster must have first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub requires: Vec<Reference>,
    /// The distributions it runs on and e2e tests it on. Absent means every distribution the
    /// catalog tests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub distributions: Vec<Distribution>,
    /// The CPU architectures of the nodes it runs on, as the node label `kubernetes.io/arch`
    /// names them. Absent means every architecture the catalog tests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub architectures: Vec<Architecture>,
    /// The Kubernetes versions it supports, as a `SemVer` range like Helm's `kubeVersion`. Absent
    /// means every version the catalog tests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub kube_version: Option<String>,
    /// The blocks a form shows inputs in, in order, after the inputs without a `group`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    /// The values a person gives or the installer generates. They are the only way to set a
    /// value: each patches the releases.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Input>,
    /// What it installs, in order.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub releases: Vec<Release>,
    /// What only a cluster app has: what it offers the cluster and how to recognise it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster: Option<Cluster>,
    /// What it exposes, its risks, and the workloads that need more than `restricted` pods.
    pub security: Security,
}

impl AsRef<Self> for App {
    fn as_ref(&self) -> &Self {
        self
    }
}

impl App {
    /// The release named `name`.
    #[must_use]
    pub fn release(&self, name: &str) -> Option<&Release> {
        self.releases.iter().find(|r| r.name() == Some(name))
    }

    /// The input named `name`.
    #[must_use]
    pub fn input(&self, name: &str) -> Option<&Input> {
        self.inputs.iter().find(|i| i.name == name)
    }

    /// The capability it provides.
    #[must_use]
    pub fn capability(&self) -> Option<&str> {
        self.cluster
            .as_ref()?
            .provides
            .as_ref()?
            .capability
            .as_deref()
    }

    /// Whether this reader can install it: its scope, every release type and every `generate`
    /// type are known. One it cannot install is not offered.
    #[must_use]
    pub fn known(&self) -> bool {
        self.scope != Scope::Unknown
            && !self.releases.iter().any(|r| matches!(r, Release::Unknown))
            && !self
                .inputs
                .iter()
                .any(|i| i.generate == Some(Generate::Unknown))
    }
}

/// An app's name, summary, licence and links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppMetadata"))]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    /// The name for people.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub name: String,
    /// What it is or gives the cluster, in one plain sentence.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::LINE)))]
    pub summary: String,
    /// The summary in other languages.
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<Summary>,
    /// An SPDX expression for the software, its images and charts.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub license: String,
    /// The URL of the text of each `LicenseRef-` licence in `license`, by its id.
    #[serde(default, skip_serializing_if = "LicenseUrls::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend(
        "propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LICENSE_REF},
        "additionalProperties" = {"type": "string", "format": "uri", "pattern": crate::schema::pattern::HTTPS}
    )))]
    pub license_urls: LicenseUrls,
    /// The project's home page.
    #[cfg_attr(feature = "schema", schemars(url))]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::HTTP)))]
    pub homepage: String,
    /// The upstream docs on how to use it. A project app gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(url))]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::HTTPS)))]
    pub docs: Option<String>,
    /// The tag of its main image. A project app gives it; a cluster app's releases carry their
    /// versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub version: Option<String>,
}

/// What only a cluster app has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Cluster {
    /// What it offers other software in the cluster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provides: Option<Provides>,
    /// How to recognise an installation that Zeabur did not make.
    pub detection: Detection,
    /// Values it adds to releases of other apps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contributes: Vec<Contribution>,
    /// What the upstream keeps on uninstall.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leftovers: Vec<String>,
    /// Read-only checks of an installed app.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub health: Vec<Health>,
    /// Where the objects of its kinds belong in a project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placement: Vec<Placement>,
    /// The CRDs of `detection.crds` whose objects it writes itself, so they do not mean anyone
    /// uses it.
    #[serde(
        default,
        rename = "internalCRDs",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub internal_crds: Vec<String>,
    /// What it needs beyond its measured idle use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Resources>,
}

/// What an app exposes, its risks, and the workloads whose pods need more than `restricted`.
///
/// The Pod Security level of each namespace comes from the rendered pods. `baseline` and
/// `privileged` name the workloads that need more than `restricted`, and a risk tells why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppSecurity"))]
#[serde(rename_all = "camelCase")]
pub struct Security {
    /// What it exposes, or what its RBAC lets it do.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub summary: String,
    /// The summary in other languages.
    #[serde(default, skip_serializing_if = "Locales::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<Summary>,
    /// Its risks and how each is mitigated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub risks: Vec<Risk>,
    /// Services with no sign-in or key of their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub unauthenticated: Vec<String>,
    /// Workloads whose pods run at the `baseline` level, by `metadata.name`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub baseline: Vec<String>,
    /// Workloads whose pods run at the `privileged` level, by `metadata.name`. Only a cluster app
    /// has them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub privileged: Vec<String>,
}

/// One install step of an app, by its `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppRelease"))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Release {
    /// A Helm chart.
    Helm(HelmRelease),
    /// Files downloaded from URLs.
    Manifest(ManifestRelease),
    /// Objects in a file next to `app.yaml`.
    Inline(InlineRelease),
    /// A type this reader does not know. An app with it is not offered.
    #[serde(other)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Unknown,
}

impl Release {
    /// Its name in the file.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Helm(r) => Some(&r.name),
            Self::Manifest(r) => Some(&r.name),
            Self::Inline(r) => Some(&r.name),
            Self::Unknown => None,
        }
    }

    /// The namespace it installs into; `None` in a project app, where the installer picks it.
    #[must_use]
    pub fn namespace(&self) -> Option<&str> {
        match self {
            Self::Helm(r) => r.namespace.as_deref(),
            Self::Manifest(r) => r.namespace.as_deref(),
            Self::Inline(r) => r.namespace.as_deref(),
            Self::Unknown => None,
        }
    }

    /// The CRDs whose presence skips it.
    #[must_use]
    pub fn skip_if_present(&self) -> &[String] {
        match self {
            Self::Helm(r) => &r.skip_if_present,
            Self::Manifest(r) => &r.skip_if_present,
            Self::Inline(r) => &r.skip_if_present,
            Self::Unknown => &[],
        }
    }

    /// The chart release, if it is one.
    #[must_use]
    pub const fn helm(&self) -> Option<&HelmRelease> {
        match self {
            Self::Helm(r) => Some(r),
            Self::Manifest(_) | Self::Inline(_) | Self::Unknown => None,
        }
    }
}

/// A release of a Helm chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppHelmRelease"))]
#[serde(rename_all = "camelCase")]
pub struct HelmRelease {
    /// Its name in the file.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The namespace it installs into. A cluster app gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub namespace: Option<String>,
    /// The Helm release name, when it is not `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    /// Skip it when these CRDs exist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_if_present: Vec<String>,
    /// `oci://registry/path/chart`, or a chart name in `repo`.
    pub chart: String,
    /// The HTTP chart repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::HTTPS)))]
    pub repo: Option<String>,
    /// The chart version.
    pub version: String,
    /// The OCI manifest digest, or the SHA-256 of the chart archive.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::DIGEST)))]
    pub chart_digest: String,
    /// Images, without tag, that the chart cannot pin by digest.
    #[serde(
        default,
        rename = "unpinnedImages",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub unpinned_images: Vec<String>,
    /// Helm values. An input's patch without a `target` changes them before Helm merges
    /// anything.
    #[serde(default, skip_serializing_if = "Values::is_empty")]
    pub values: Values,
}

impl HelmRelease {
    /// The Helm release name.
    #[must_use]
    pub fn helm_name(&self) -> &str {
        self.release_name.as_deref().unwrap_or(&self.name)
    }
}

/// A release of files downloaded from URLs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppManifestRelease"))]
#[serde(rename_all = "camelCase")]
pub struct ManifestRelease {
    /// Its name in the file.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The namespace it installs into. A cluster app gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub namespace: Option<String>,
    /// Skip it when these CRDs exist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_if_present: Vec<String>,
    /// The URLs, with `{version}` for `version`.
    #[cfg_attr(feature = "schema", schemars(inner(regex(pattern = crate::schema::pattern::VERSION_FIELD))))]
    pub urls: Vec<String>,
    /// The version.
    pub version: String,
    /// The `sha256:<hex>` digest of each file, in the order of `urls`.
    #[cfg_attr(feature = "schema", schemars(inner(regex(pattern = crate::schema::pattern::DIGEST))))]
    pub url_digests: Vec<String>,
}

impl ManifestRelease {
    /// The URLs with `{version}` replaced.
    #[must_use]
    pub fn resolved_urls(&self) -> Vec<String> {
        self.urls
            .iter()
            .map(|u| u.replace("{version}", &self.version))
            .collect()
    }
}

/// A release of the objects in a file next to `app.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppInlineRelease"))]
#[serde(rename_all = "camelCase")]
pub struct InlineRelease {
    /// Its name in the file.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The namespace it installs into. A cluster app gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub namespace: Option<String>,
    /// Skip it when these CRDs exist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_if_present: Vec<String>,
    /// The file of YAML objects, next to `app.yaml`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::FILE)))]
    pub file: String,
}

/// A rule of a scope that an app breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppProblem {
    /// The scope is unknown.
    UnknownScope,
    /// A project app's release names a namespace; the installer picks it.
    ProjectNamespace,
    /// A cluster app's release names no namespace.
    ClusterNamespace,
    /// A project app has a Helm release, which its installer does not support yet.
    ProjectHelm,
    /// A project app has a `cluster` block.
    ProjectCluster,
    /// A cluster app has no `cluster` block.
    ClusterWithoutBlock,
    /// A cluster app has no `distributions` or `kubeVersion`.
    ClusterField {
        /// The field.
        field: &'static str,
    },
    /// A project app has no `metadata.docs` or `metadata.version`.
    ProjectField {
        /// The field.
        field: &'static str,
    },
    /// A cluster app has an input named `name`, which names an instance of a project app.
    ClusterInstance,
    /// The `default` of an input does not fit its schema.
    Default {
        /// Why.
        problem: ValueProblem,
    },
    /// The file of an inline release is no YAML of objects.
    File {
        /// What the reader said.
        error: String,
    },
    /// A manifest release has not one digest per URL.
    Digests,
    /// A patch's target names no object of the file, or more than one.
    TargetMissing {
        /// The target.
        target: String,
    },
    /// The default of an input is not what the release holds where a patch replaces it.
    DefaultHeld {
        /// The JSON Pointer the patch replaces.
        path: String,
    },
    /// An object of a project app's inline release is of a cluster-scoped kind.
    FileClusterScoped {
        /// The object's `kind`.
        kind: String,
        /// The object's `metadata.name`.
        name: String,
    },
    /// An object of a project app's inline release names a namespace.
    FileNamespace {
        /// The object's `metadata.name`.
        name: String,
    },
    /// A project app names `privileged` workloads.
    ProjectPrivileged,
    /// A workload named in `baseline` or `privileged` has no risk, while the app has none.
    LevelWithoutRisk,
    /// A project app's `secretRef` names a namespace, or a cluster app's names none.
    SecretNamespace {
        /// The scope.
        scope: Scope,
    },
    /// Two inputs, releases or groups share a name.
    Twice {
        /// The name.
        name: String,
    },
    /// An input names a group the app does not have.
    UnknownGroup {
        /// The group.
        group: String,
    },
    /// A patch names a release the app does not have, or names none while the app has more
    /// than one.
    PatchRelease {
        /// The release it names, if any.
        release: Option<String>,
    },
    /// A patch without a `target` names a release that is no Helm release, or a patch with a
    /// `target` names a Helm release.
    PatchTarget,
    /// A shown input has no `label` or `locales`.
    Unlabelled,
    /// A shown input has no patch and no `secretRef`, so its value goes nowhere.
    Unused,
    /// A generated input has `required` or a `group`, or a random one has no `secretRef`.
    Generated,
    /// An input of `type: array` has no scalar `items`, or another type has `items`.
    Items,
    /// `format: namespace` is on an input that is no string and no list of strings.
    Format,
}

impl fmt::Display for AppProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownScope => f.write_str("the scope is project or cluster"),
            Self::ProjectNamespace => {
                f.write_str("a project app names no namespace; the installer picks it")
            }
            Self::ClusterNamespace => f.write_str("a cluster app names the namespace"),
            Self::ProjectHelm => {
                f.write_str("a project app has no helm release until its installer supports one")
            }
            Self::ProjectCluster => f.write_str("only a cluster app has a cluster block"),
            Self::ClusterWithoutBlock => {
                f.write_str("a cluster app needs a cluster block with its detection")
            }
            Self::ClusterField { field } => write!(f, "a cluster app needs {field}"),
            Self::ProjectField { field } => write!(f, "a project app needs metadata.{field}"),
            Self::Default { problem } => {
                write!(f, "the default does not fit the schema: {problem}")
            }
            Self::Digests => f.write_str("a manifest release has one digest per URL, in order"),
            Self::TargetMissing { target } => {
                write!(
                    f,
                    "the target {target} names no object of the file, or more than one"
                )
            }
            Self::DefaultHeld { path } => {
                write!(f, "the default is not what the release holds at {path}")
            }
            Self::FileClusterScoped { kind, name } => write!(
                f,
                "the {kind} {name} is cluster-scoped; a project app holds only namespaced objects"
            ),
            Self::File { error } => write!(f, "the file is no YAML of objects: {error}"),
            Self::FileNamespace { name } => write!(
                f,
                "the object {name} names a namespace; a project app's installer picks it"
            ),
            Self::ClusterInstance => {
                f.write_str("a cluster app is installed once, so no input names an instance")
            }
            Self::ProjectPrivileged => f.write_str("a project app has no privileged workloads"),
            Self::LevelWithoutRisk => {
                f.write_str("a workload above restricted needs a risk that says why")
            }
            Self::SecretNamespace {
                scope: Scope::Cluster,
            } => f.write_str("a cluster app's secretRef names its namespace"),
            Self::SecretNamespace { .. } => {
                f.write_str("a project app's secretRef names no namespace")
            }
            Self::Twice { name } => write!(f, "{name} is named twice"),
            Self::UnknownGroup { group } => write!(f, "there is no group {group}"),
            Self::PatchRelease { release: Some(r) } => write!(f, "there is no release {r}"),
            Self::PatchRelease { release: None } => {
                f.write_str("the app has more than one release, so a patch names its release")
            }
            Self::PatchTarget => f.write_str(
                "a patch without a target changes the values of a helm release, and a patch \
                 with a target changes an object of an inline or manifest release",
            ),
            Self::Unlabelled => f.write_str("an input a person sees needs a label and locales"),
            Self::Unused => f.write_str("an input needs a patch or a secretRef"),
            Self::Generated => f.write_str(
                "a generated input has no required or group, and random bytes go into a \
                 secretRef",
            ),
            Self::Items => f.write_str("a list input has scalar items, and only a list has items"),
            Self::Format => f.write_str("format namespace is for a string or a list of strings"),
        }
    }
}

/// Kinds that are cluster-scoped or grant rights across the cluster, of any API version. A
/// project app holds none.
pub const CLUSTER_SCOPED: [&str; 12] = [
    "Namespace",
    "Node",
    "PersistentVolume",
    "StorageClass",
    "CustomResourceDefinition",
    "ClusterRole",
    "ClusterRoleBinding",
    "MutatingWebhookConfiguration",
    "ValidatingWebhookConfiguration",
    "APIService",
    "PriorityClass",
    "CertificateSigningRequest",
];

/// The `kind` and `metadata` of an object of an inline release.
#[derive(Deserialize)]
struct Object {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    metadata: ObjectMetadata,
}

#[derive(Default, Deserialize)]
struct ObjectMetadata {
    #[serde(default)]
    name: String,
    #[serde(default)]
    namespace: Option<String>,
}

/// The release a patch of `app` changes: the one it names, or the only one.
fn patch_release<'a>(app: &'a App, patch: &Patch) -> Option<&'a Release> {
    match &patch.release {
        Some(name) => app.release(name),
        None if app.releases.len() == 1 => app.releases.first(),
        None => None,
    }
}

/// The rules of the files of `app`'s inline releases, by name in `files`, added to `found`.
///
/// Each file is YAML of objects; a project app's objects name no namespace and are of no
/// cluster-scoped kind; and the default of each input is what the objects hold where it patches
/// them.
#[expect(
    clippy::disallowed_types,
    reason = "an inline release holds Kubernetes objects of any kind, custom resources included"
)]
pub fn file_problems(app: &App, files: &BTreeMap<String, String>, found: &mut Problems) {
    for (i, release) in app.releases.iter().enumerate() {
        let Release::Inline(inline) = release else {
            continue;
        };
        let at = FieldPath::root().key("releases").index(i).key("file");
        let Some(text) = files.get(&inline.file) else {
            continue;
        };
        let objects: Vec<serde_json::Value> = match serde_saphyr::from_multiple(text) {
            Ok(objects) => objects
                .into_iter()
                .filter(|o: &serde_json::Value| !o.is_null())
                .collect(),
            Err(e) => {
                let error = e.to_string();
                found.push(at, AppProblem::File { error });
                continue;
            }
        };
        if app.scope == Scope::Project {
            for object in &objects {
                let Ok(object) = Object::deserialize(object) else {
                    continue;
                };
                let name = object.metadata.name;
                if object.metadata.namespace.is_some() {
                    found.push(at.clone(), AppProblem::FileNamespace { name });
                } else if CLUSTER_SCOPED.contains(&object.kind.as_str()) {
                    let kind = object.kind;
                    found.push(at.clone(), AppProblem::FileClusterScoped { kind, name });
                }
            }
        }
        for (n, input) in app.inputs.iter().enumerate() {
            let default = input.schema.default.as_ref();
            let default = default.filter(|d| input.schema.answer_problem(d).is_none());
            for (p, patch) in input.patches.iter().enumerate() {
                let (Some(target), Some(r)) = (&patch.target, patch_release(app, patch)) else {
                    continue;
                };
                if r.name() != Some(&inline.name) {
                    continue;
                }
                let at = FieldPath::root()
                    .key("inputs")
                    .index(n)
                    .key("patches")
                    .index(p);
                let generated_secret = target.kind == "Secret"
                    && target.group.is_none()
                    && app.inputs.iter().any(|i| {
                        i.generate.is_some()
                            && i.secret_ref.as_ref().is_some_and(|s| s.name == target.name)
                    });
                if generated_secret {
                    continue;
                }
                let Some(object) =
                    crate::input::target(&objects, target).and_then(|o| objects.get(o))
                else {
                    let target = target.to_string();
                    found.push(at.key("target"), AppProblem::TargetMissing { target });
                    continue;
                };
                let Some(default) = default else {
                    continue;
                };
                if let Some(path) = crate::input::default_mismatch(&patch.patch, default, object) {
                    let path = path.to_owned();
                    found.push(at, AppProblem::DefaultHeld { path });
                }
            }
        }
    }
}

/// The input of a project app whose value names the instance, so that a namespace holds more
/// than one.
pub const INSTANCE: &str = "name";

/// The rules of `app`'s scope and of its inputs, added to `found`.
#[expect(
    clippy::too_many_lines,
    reason = "one pass over the app, rule by rule, as the scope table lists them"
)]
pub fn problems(app: &App, found: &mut Problems) {
    let root = FieldPath::root();
    let scope = app.scope;
    let project = scope == Scope::Project;
    if scope == Scope::Unknown {
        found.push(root.key("scope"), AppProblem::UnknownScope);
        return;
    }
    if project {
        for (field, value) in [
            ("docs", &app.metadata.docs),
            ("version", &app.metadata.version),
        ] {
            if value.is_none() {
                found.push(
                    root.clone().key("metadata"),
                    AppProblem::ProjectField { field },
                );
            }
        }
        if app.cluster.is_some() {
            found.push(root.clone().key("cluster"), AppProblem::ProjectCluster);
        }
        if !app.security.privileged.is_empty() {
            let at = root.clone().key("security").key("privileged");
            found.push(at, AppProblem::ProjectPrivileged);
        }
    } else {
        if app.cluster.is_none() {
            found.push(root.clone(), AppProblem::ClusterWithoutBlock);
        }
        if app.input(INSTANCE).is_some() {
            found.push(root.clone().key("inputs"), AppProblem::ClusterInstance);
        }
        if app.distributions.is_empty() {
            let field = "distributions";
            found.push(root.clone(), AppProblem::ClusterField { field });
        }
        if app.kube_version.is_none() {
            let field = "kubeVersion";
            found.push(root.clone(), AppProblem::ClusterField { field });
        }
    }
    let above_restricted = !app.security.baseline.is_empty() || !app.security.privileged.is_empty();
    if above_restricted && app.security.risks.is_empty() {
        found.push(root.clone().key("security"), AppProblem::LevelWithoutRisk);
    }
    let mut releases = BTreeMap::new();
    for (i, release) in app.releases.iter().enumerate() {
        let at = root.clone().key("releases").index(i);
        let Some(name) = release.name() else {
            continue;
        };
        if releases.insert(name, release).is_some() {
            let name = name.to_owned();
            found.push(at.clone().key("name"), AppProblem::Twice { name });
        }
        match (project, release.namespace()) {
            (true, Some(_)) => {
                found.push(at.clone().key("namespace"), AppProblem::ProjectNamespace);
            }
            (false, None) => found.push(at.clone(), AppProblem::ClusterNamespace),
            _ => {}
        }
        if let Release::Manifest(manifest) = release
            && manifest.urls.len() != manifest.url_digests.len()
        {
            found.push(at.clone().key("urlDigests"), AppProblem::Digests);
        }
        if project && release.helm().is_some() {
            found.push(at.key("type"), AppProblem::ProjectHelm);
        }
    }
    let mut groups = Vec::new();
    for (i, group) in app.groups.iter().enumerate() {
        if groups.contains(&group.name.as_str()) {
            let name = group.name.clone();
            found.push(
                root.clone().key("groups").index(i),
                AppProblem::Twice { name },
            );
        }
        groups.push(&group.name);
    }
    let mut names = Vec::new();
    for (i, input) in app.inputs.iter().enumerate() {
        let at = root.clone().key("inputs").index(i);
        if names.contains(&input.name.as_str()) {
            let name = input.name.clone();
            found.push(at.clone().key("name"), AppProblem::Twice { name });
        }
        names.push(&input.name);
        if let Some(group) = &input.group
            && !groups.contains(&group.as_str())
        {
            let group = group.clone();
            found.push(at.clone().key("group"), AppProblem::UnknownGroup { group });
        }
        if let Some(secret) = &input.secret_ref
            && secret.namespace.is_some() == project
        {
            found.push(
                at.clone().key("secretRef"),
                AppProblem::SecretNamespace { scope },
            );
        }
        if let Some(how) = input.generate {
            let random = matches!(how, Generate::Random { .. });
            if input.required || input.group.is_some() || (random && input.secret_ref.is_none()) {
                found.push(at.clone(), AppProblem::Generated);
            }
        } else {
            if input.label.is_none() || input.locales.is_empty() {
                found.push(at.clone(), AppProblem::Unlabelled);
            }
            if input.patches.is_empty() && input.secret_ref.is_none() {
                found.push(at.clone(), AppProblem::Unused);
            }
        }
        let schema = &input.schema;
        if let Some(problem) = schema
            .default
            .as_ref()
            .and_then(|d| schema.answer_problem(d))
        {
            found.push(
                at.clone().key("schema").key("default"),
                AppProblem::Default { problem },
            );
        }
        let scalar_items = schema
            .items
            .as_deref()
            .is_some_and(|items| items.kind != ValueType::Array && items.items.is_none());
        if (schema.kind == ValueType::Array) != scalar_items {
            found.push(at.clone().key("schema"), AppProblem::Items);
        }
        let strings = match schema.kind {
            ValueType::String => true,
            ValueType::Array => schema
                .items
                .as_deref()
                .is_some_and(|items| items.kind == ValueType::String),
            ValueType::Integer | ValueType::Boolean => false,
        };
        let format =
            schema.format.is_some() || schema.items.as_deref().is_some_and(|i| i.format.is_some());
        if format && !strings {
            found.push(at.clone().key("schema"), AppProblem::Format);
        }
        for (j, patch) in input.patches.iter().enumerate() {
            let at = at.clone().key("patches").index(j);
            let release = match &patch.release {
                Some(name) => releases.get(name.as_str()).copied(),
                None if app.releases.len() == 1 => app.releases.first(),
                None => None,
            };
            let Some(release) = release else {
                let release = patch.release.clone();
                found.push(at.key("release"), AppProblem::PatchRelease { release });
                continue;
            };
            if patch.target.is_none() != release.helm().is_some() {
                found.push(at, AppProblem::PatchTarget);
                continue;
            }
            let default = input.schema.default.as_ref();
            let default = default.filter(|d| input.schema.answer_problem(d).is_none());
            if let (Some(helm), Some(default)) = (release.helm(), default) {
                let values = serde_json::Value::Object(helm.values.clone());
                if let Some(path) = crate::input::default_mismatch(&patch.patch, default, &values) {
                    let path = path.to_owned();
                    found.push(at, AppProblem::DefaultHeld { path });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::check::from_yaml;
    use crate::input::{Answer, Scalar, Target};
    use crate::problem::{Problem, ProblemKind};

    const CLUSTER: &str = r"
apiVersion: catalog.zeabur.com/v4
kind: App
metadata:
  name: Traefik Proxy
  summary: Routes traffic.
  locales: {zh-TW: {summary: 轉送流量。}}
  license: MIT
  homepage: https://traefik.io
scope: cluster
distributions: [k3s]
kubeVersion: '>=1.30.0-0'
inputs:
  - name: replicas
    label: Traefik pods
    description: How many pods run.
    locales: {zh-TW: {label: Traefik Pod 數, description: 要跑幾個 Pod。}}
    schema: {type: integer, minimum: 1, default: 1}
    patches:
      - release: traefik
        patch: [{op: replace, path: /deployment/replicas, value: $value}]
  - name: watchNamespaces
    label: Namespaces
    description: The namespaces it watches.
    locales: {zh-TW: {label: 命名空間, description: 它看的命名空間。}}
    schema: {type: array, items: {type: string, format: namespace}}
    patches:
      - release: traefik
        patch: [{op: replace, path: /watch, value: $value}]
  - name: bouncerKey
    description: The key of the bouncer.
    generate: {type: random, bytes: 32, encoding: hex}
    schema: {type: string}
    secretRef: {name: bouncer, key: key, namespace: traefik}
releases:
  - name: traefik
    type: helm
    namespace: traefik
    chart: traefik
    repo: https://traefik.github.io/charts
    version: 1.0.0
    chartDigest: sha256:0000000000000000000000000000000000000000000000000000000000000000
    values: {deployment: {replicas: 1}, watch: []}
  - {name: dashboard, type: inline, namespace: traefik, file: dashboard.yaml}
cluster:
  detection: {crds: [ingressroutes.traefik.io]}
security:
  summary: Reads Ingresses.
  privileged: [traefik]
  risks:
    - risk: Runs privileged.
      mitigation: Nothing else runs there.
      locales: {zh-TW: {risk: 特權執行。, mitigation: 那裡不跑別的。}}
";

    fn read(text: &str) -> App {
        from_yaml(Path::new("app.yaml"), text).unwrap()
    }

    fn rules(app: &App) -> Vec<String> {
        let mut found = Problems::new(Path::new("app.yaml"));
        problems(app, &mut found);
        found
            .into_vec()
            .into_iter()
            .map(|p: Problem| {
                assert!(matches!(p.kind, ProblemKind::App(_)));
                format!("{}: {}", p.at, p.kind)
            })
            .collect()
    }

    #[test]
    fn a_list_default_fits_its_items() {
        let mut app = read(CLUSTER);
        app.inputs[1].schema.default = Some(Answer::List(Vec::new()));
        assert_eq!(rules(&app), Vec::<String>::new());
        app.inputs[1].schema.default = Some(Answer::List(vec![Scalar::String("web".to_owned())]));
        assert_eq!(
            rules(&app),
            ["inputs[1].patches[0]: the default is not what the release holds at /watch"]
        );
        app.inputs[1].schema.default = Some(Answer::List(vec![Scalar::Integer(1)]));
        app.inputs[0].schema.default = Some(Answer::List(Vec::new()));
        assert_eq!(
            rules(&app),
            [
                "inputs[0].schema.default: the default does not fit the schema: it is not of the \
                 type Integer",
                "inputs[1].schema.default: the default does not fit the schema: it is not of the \
                 type String",
            ]
        );
    }

    #[test]
    fn a_project_app_file_holds_objects_without_a_namespace() {
        let mut app = read(CLUSTER);
        app.scope = Scope::Project;
        let file = |text: &str| BTreeMap::from([("dashboard.yaml".to_owned(), text.to_owned())]);
        let mut found = Problems::new(Path::new("app.yaml"));
        file_problems(
            &app,
            &file("kind: Service\nmetadata: {name: web}\n---\n"),
            &mut found,
        );
        file_problems(
            &app,
            &file("kind: Service\nmetadata: {name: web, namespace: other}\n"),
            &mut found,
        );
        file_problems(
            &app,
            &file("kind: ClusterRole\nmetadata: {name: reader}\n"),
            &mut found,
        );
        file_problems(&app, &file("kind: [\n"), &mut found);
        let got: Vec<String> = found
            .into_vec()
            .into_iter()
            .map(|p| format!("{}: {}", p.at, p.kind))
            .collect();
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!(
            got[0],
            "releases[1].file: the object web names a namespace; a project app's installer picks it"
        );
        assert_eq!(
            got[1],
            "releases[1].file: the ClusterRole reader is cluster-scoped; a project app holds only \
             namespaced objects"
        );
        assert!(got[2].starts_with("releases[1].file: the file is no YAML of objects"));
    }

    #[test]
    fn a_manifest_release_has_a_digest_per_url() {
        let mut app = read(CLUSTER);
        app.releases.push(
            serde_saphyr::from_str(
                "{name: crds, type: manifest, namespace: traefik, urls: [https://example.com/a.yaml], \
                 version: v1, urlDigests: []}",
            )
            .unwrap(),
        );
        app.inputs[0].patches[0].release = Some("traefik".to_owned());
        assert_eq!(
            rules(&app),
            ["releases[2].urlDigests: a manifest release has one digest per URL, in order"]
        );
    }

    #[test]
    fn a_default_is_what_the_object_holds() {
        let mut app = read(CLUSTER);
        app.inputs[0].patches[0].release = Some("dashboard".to_owned());
        app.inputs[0].patches[0].target = Some(Target {
            group: None,
            version: None,
            kind: "ConfigMap".to_owned(),
            name: "dashboard".to_owned(),
        });
        app.inputs[0].patches[0].patch =
            serde_saphyr::from_str("[{op: replace, path: /data/replicas, value: $value}]").unwrap();
        let files = |held: &str| {
            let text = format!(
                "kind: ConfigMap\nmetadata: {{name: dashboard}}\ndata: {{replicas: {held}}}\n"
            );
            BTreeMap::from([("dashboard.yaml".to_owned(), text)])
        };
        let found = |app: &App, held: &str| {
            let mut found = Problems::new(Path::new("app.yaml"));
            file_problems(app, &files(held), &mut found);
            found
                .into_vec()
                .into_iter()
                .map(|p| format!("{}: {}", p.at, p.kind))
                .collect::<Vec<_>>()
        };
        assert_eq!(found(&app, "1"), Vec::<String>::new());
        app.inputs[0].patches[0].target.as_mut().unwrap().name = "other".to_owned();
        assert_eq!(
            found(&app, "1"),
            [
                "inputs[0].patches[0].target: the target ConfigMap/other names no object of the \
              file, or more than one"
            ]
        );
        app.inputs[0].patches[0].target.as_mut().unwrap().name = "dashboard".to_owned();
        assert_eq!(
            found(&app, "2"),
            ["inputs[0].patches[0]: the default is not what the release holds at /data/replicas"]
        );
    }

    #[test]
    fn a_cluster_app_reads_strictly_and_keeps_its_rules() {
        let app = read(CLUSTER);
        assert_eq!(app.scope, Scope::Cluster);
        assert!(app.known());
        assert_eq!(rules(&app), Vec::<String>::new());
    }

    #[test]
    fn a_project_app_names_no_namespace_and_installs_no_chart() {
        let mut app = read(CLUSTER);
        app.scope = Scope::Project;
        app.metadata.docs = Some("https://doc.traefik.io".to_owned());
        app.metadata.version = Some("3".to_owned());
        assert_eq!(
            rules(&app),
            [
                "cluster: only a cluster app has a cluster block",
                "security.privileged: a project app has no privileged workloads",
                "releases[0].namespace: a project app names no namespace; the installer picks it",
                "releases[0].type: a project app has no helm release until its installer supports one",
                "releases[1].namespace: a project app names no namespace; the installer picks it",
                "inputs[2].secretRef: a project app's secretRef names no namespace",
            ]
        );
    }

    #[test]
    fn a_patch_without_a_target_changes_a_helm_release_only() {
        let mut app = read(CLUSTER);
        app.inputs[0].patches[0].release = Some("dashboard".to_owned());
        app.inputs[1].patches[0].release = None;
        app.inputs[2].generate = Some(Generate::ClusterIp);
        app.inputs[2].secret_ref = None;
        assert_eq!(
            rules(&app),
            [
                "inputs[0].patches[0]: a patch without a target changes the values of a helm \
                 release, and a patch with a target changes an object of an inline or manifest \
                 release",
                "inputs[1].patches[0].release: the app has more than one release, so a patch \
                 names its release",
            ]
        );
    }

    #[test]
    fn a_list_input_has_scalar_items_and_a_person_sees_a_label() {
        let mut app = read(CLUSTER);
        app.inputs[1].schema.items = None;
        app.inputs[0].label = None;
        app.inputs[0].schema.format = app.inputs[1].schema.format;
        assert_eq!(
            rules(&app),
            [
                "inputs[0]: an input a person sees needs a label and locales",
                "inputs[1].schema: a list input has scalar items, and only a list has items",
            ]
        );
    }
}
