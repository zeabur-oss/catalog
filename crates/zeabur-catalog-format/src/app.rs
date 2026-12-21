//! `apps/<id>/app.yaml` [app-format]: one schema for what a project member installs into a
//! project and what a cluster administrator installs into the cluster.
//!
//! The `scope` is the one essential difference. A `project` app goes into a namespace that the
//! installer picks and can be installed many times. A `cluster` app goes into the namespaces its
//! releases name, once, and may hold cluster-scoped objects. [`problems`] holds the rules of each
//! scope.
//!
//! [app-format]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/app-format.mdx

use std::fmt;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::{
    ApiVersion, Architecture, Distribution, Generate, LicenseUrls, Locales, PodSecurity, Reference,
    Summary,
};
use crate::component::{Contribution, Detection, Health, Provides, Resources};
use crate::input::Input;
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
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<Summary>,
    /// Its risks and how each is mitigated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub risks: Vec<Risk>,
    /// Services with no sign-in or key of their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub unauthenticated: Vec<String>,
    /// The Pod Security level the installer writes on the app's namespaces. Every rendered pod
    /// passes it.
    #[serde(default = "restricted", skip_serializing_if = "is_restricted")]
    #[expect(
        clippy::struct_field_names,
        reason = "the file's key is podSecurity, as Kubernetes names it"
    )]
    pub pod_security: PodSecurity,
}

const fn restricted() -> PodSecurity {
    PodSecurity::Restricted
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_restricted(level: &PodSecurity) -> bool {
    *level == PodSecurity::Restricted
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
    /// A project app's pods run at `privileged`.
    ProjectPrivileged,
    /// Pods above `restricted` without a risk that says why.
    LevelWithoutRisk,
    /// What installing the app needs of its inputs and files is not there.
    Broken {
        /// What is wrong.
        message: String,
    },
    /// A `secretRef` names a namespace in a project app, or none in a cluster app.
    SecretNamespace {
        /// The app's scope.
        scope: Scope,
    },
}

impl fmt::Display for AppProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownScope => f.write_str("the scope is project or cluster"),
            Self::ProjectNamespace => {
                f.write_str("a project app names no namespace; the installer picks it")
            }
            Self::ClusterNamespace => f.write_str("a cluster app's release names its namespace"),
            Self::ProjectHelm => {
                f.write_str("a project app has no helm release until its installer supports one")
            }
            Self::ProjectCluster => f.write_str("only a cluster app has a cluster block"),
            Self::ClusterWithoutBlock => f.write_str("a cluster app has a cluster block"),
            Self::ClusterField { field } => write!(f, "a cluster app needs {field}"),
            Self::ProjectField { field } => write!(f, "a project app needs metadata.{field}"),
            Self::ClusterInstance => {
                f.write_str("a cluster app is installed once, so no input names an instance")
            }
            Self::ProjectPrivileged => f.write_str("a project app's pods are not privileged"),
            Self::LevelWithoutRisk => {
                f.write_str("pods above restricted need a risk that says why")
            }
            Self::Broken { message } => f.write_str(message),
            Self::SecretNamespace {
                scope: Scope::Project,
            } => f.write_str("a project app's secretRef names no namespace"),
            Self::SecretNamespace { .. } => {
                f.write_str("a cluster app's secretRef names its namespace")
            }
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

/// The input of a project app whose value names the instance, so that a namespace holds more
/// than one.
pub const INSTANCE: &str = "name";

/// The rules of `app`'s scope, added to `found`. Its inputs and objects pass the checks that
/// every catalog file passes.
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
        if app.security.pod_security == PodSecurity::Privileged {
            let at = root.clone().key("security").key("podSecurity");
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
    if app.security.pod_security != PodSecurity::Restricted && app.security.risks.is_empty() {
        found.push(root.clone().key("security"), AppProblem::LevelWithoutRisk);
    }
    for (i, release) in app.releases.iter().enumerate() {
        let at = root.clone().key("releases").index(i);
        match (project, release.namespace()) {
            (true, Some(_)) => {
                found.push(at.clone().key("namespace"), AppProblem::ProjectNamespace);
            }
            (false, None) => found.push(at.clone(), AppProblem::ClusterNamespace),
            _ => {}
        }
        if project && release.helm().is_some() {
            found.push(at.key("type"), AppProblem::ProjectHelm);
        }
    }
    for (i, input) in app.inputs.iter().enumerate() {
        if let Some(secret) = &input.secret_ref
            && secret.namespace.is_some() == project
        {
            let at = root.clone().key("inputs").index(i).key("secretRef");
            found.push(at, AppProblem::SecretNamespace { scope });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::check::from_yaml;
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
  locales: {zh-TW: {summary: 讀 Ingress。}}
  podSecurity: privileged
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
    fn a_cluster_app_reads_strictly_and_keeps_its_rules() {
        let app = read(CLUSTER);
        assert_eq!(app.scope, Scope::Cluster);
        assert_eq!(app.security.pod_security, PodSecurity::Privileged);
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
                "security.podSecurity: a project app's pods are not privileged",
                "releases[0].namespace: a project app names no namespace; the installer picks it",
                "releases[0].type: a project app has no helm release until its installer supports one",
                "releases[1].namespace: a project app names no namespace; the installer picks it",
                "inputs[2].secretRef: a project app's secretRef names no namespace",
            ]
        );
    }

    #[test]
    fn pods_above_restricted_need_a_risk() {
        let mut app = read(CLUSTER);
        app.security.risks.clear();
        assert_eq!(
            rules(&app),
            ["security: pods above restricted need a risk that says why"]
        );
        app.security.pod_security = PodSecurity::Restricted;
        assert_eq!(rules(&app), Vec::<String>::new());
    }
}
