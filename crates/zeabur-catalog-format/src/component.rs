//! `components/<id>/component.yaml` [component-format].
//!
//! [component-format]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/component-format.mdx

use std::collections::BTreeMap;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::{
    ApiVersion, Architecture, Distribution, Generate, LicenseUrls, Locales, PodSecurity, Reference,
    SecretRef, Summary, WorkloadKind,
};
use crate::values::Values;

/// The `kind` of a component file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ComponentKind {
    /// `Component`.
    Component,
}

/// One upstream project that a cluster administrator installs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Component {
    /// `catalog.zeabur.com/v2`.
    pub api_version: ApiVersion,
    /// `Component`.
    pub kind: ComponentKind,
    /// Its name and summary.
    pub metadata: Metadata,
    /// The distributions it runs on and e2e tests it on.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub distributions: Vec<Distribution>,
    /// The CPU architectures of the nodes it runs on, as the node label `kubernetes.io/arch`
    /// names them. Absent means every architecture the catalog tests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub architectures: Vec<Architecture>,
    /// The Kubernetes versions it supports, as a `SemVer` range like Helm's `kubeVersion`.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub kube_version: String,
    /// The components installed before it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub requires: Vec<Reference>,
    /// The Secrets an installer creates before the releases: given by a person, or generated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<Secret>,
    /// What it installs, in order.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub releases: Vec<Release>,
    /// What it offers other software in the cluster.
    #[serde(default)]
    pub provides: Option<Provides>,
    /// The CRDs of `detection.crds` whose objects it writes itself, so they do not mean anyone
    /// uses it.
    #[serde(default, rename = "internalCRDs")]
    pub internal_crds: Vec<String>,
    /// What it needs beyond its measured idle use.
    #[serde(default)]
    pub resources: Option<Resources>,
    /// Values it adds to releases of other components.
    #[serde(default)]
    pub contributes: Vec<Contribution>,
    /// How to recognise an existing installation.
    pub detection: Detection,
    /// What its RBAC lets it do and what its namespaces must allow.
    pub security: Security,
    /// Read-only checks of an installed component.
    #[serde(default)]
    pub health: Vec<Health>,
    /// What the upstream keeps on uninstall.
    #[serde(default)]
    pub leftovers: Vec<String>,
    /// Where the objects of its kinds belong in a project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placement: Vec<crate::placement::Placement>,
}

impl AsRef<Self> for Component {
    fn as_ref(&self) -> &Self {
        self
    }
}

impl Component {
    /// The capability it provides.
    #[must_use]
    pub fn capability(&self) -> Option<&str> {
        self.provides.as_ref()?.capability.as_deref()
    }

    /// The release named `name`.
    #[must_use]
    pub fn release(&self, name: &str) -> Option<&Release> {
        self.releases.iter().find(|r| r.name() == Some(name))
    }

    /// Whether this reader can install it: every release type, its pod security level and every
    /// `generate` type of its Secrets and generated values are known. One it cannot install is
    /// not offered.
    #[must_use]
    pub fn known(&self) -> bool {
        let generates = self.secrets.iter().filter_map(|s| s.generate).chain(
            self.releases
                .iter()
                .filter_map(Release::helm)
                .flat_map(|r| r.generated.iter().map(|g| g.generate)),
        );
        !self.releases.iter().any(|r| matches!(r, Release::Unknown))
            && self.security.pod_security != PodSecurity::Unknown
            && !generates.into_iter().any(|g| g == Generate::Unknown)
    }
}

/// A component's name and summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    /// The name for people.
    pub name: String,
    /// What it gives the cluster, in one plain sentence.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::LINE)))]
    pub summary: String,
    /// The summary in other languages.
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<Summary>,
    /// An SPDX expression.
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
    pub homepage: String,
}

/// What a component's RBAC lets it do and what its namespaces must allow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Security {
    /// What its RBAC lets it do.
    pub summary: String,
    /// The level its namespaces need.
    pub pod_security: PodSecurity,
}

/// What a component offers other software in the cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("minProperties" = 1)))]
pub struct Provides {
    /// The capability it offers, such as `logs`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub capability: Option<String>,
    /// An OCI registry in the cluster that nodes pull from.
    #[serde(default)]
    pub registry: Option<Registry>,
}

/// An OCI registry in the cluster that nodes pull from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Registry {
    /// The `host:port` that images name.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::HOST_PORT)))]
    pub host: String,
    /// The Secret key of the CA that signs its serving certificate.
    #[cfg_attr(feature = "schema", schemars(extend("required" = ["namespace"])))]
    pub ca_secret_ref: SecretRef,
}

/// What a component needs beyond its measured idle use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Resources {
    /// Each kind of work it does, such as a build.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub work: Vec<Work>,
}

/// One kind of work a component does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("anyOf" = [{"required": ["requests"]}, {"required": ["limits"]}, {"required": ["use"]}])))]
pub struct Work {
    /// Its name.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The requests of each pod doing one unit of work.
    #[serde(default)]
    pub requests: Option<Quantities>,
    /// The limits of each pod doing one unit of work.
    #[serde(default)]
    pub limits: Option<Quantities>,
    /// What one unit of work uses on top of the idle use.
    #[serde(default, rename = "use")]
    pub uses: Option<Quantities>,
}

/// Kubernetes quantities by resource name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("minProperties" = 1)))]
pub struct Quantities {
    /// CPU, such as `100m`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub cpu: Option<String>,
    /// Memory, such as `256Mi`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub memory: Option<String>,
}

/// One install step of a component, by its `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Release {
    /// A Helm chart.
    Helm(HelmRelease),
    /// Files downloaded from URLs.
    Manifest(ManifestRelease),
    /// Objects written in the file.
    Inline(InlineRelease),
    /// A type this reader does not know. A component with it is not offered.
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

    /// The namespace it installs into.
    #[must_use]
    pub fn namespace(&self) -> Option<&str> {
        match self {
            Self::Helm(r) => Some(&r.namespace),
            Self::Manifest(r) => Some(&r.namespace),
            Self::Inline(r) => Some(&r.namespace),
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
#[serde(rename_all = "camelCase")]
pub struct HelmRelease {
    /// Its name in the file.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The namespace it installs into.
    pub namespace: String,
    /// The Helm release name, when it is not `name`.
    #[serde(default)]
    pub release_name: Option<String>,
    /// Skip it when these CRDs exist.
    #[serde(default)]
    pub skip_if_present: Vec<String>,
    /// `oci://registry/path/chart`, or a chart name in `repo`.
    pub chart: String,
    /// The HTTP chart repository.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::HTTPS)))]
    pub repo: Option<String>,
    /// The chart version.
    pub version: String,
    /// The OCI manifest digest, or the SHA-256 of the chart archive.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::DIGEST)))]
    pub chart_digest: String,
    /// Images, without tag, that the chart cannot pin by digest.
    #[serde(default, rename = "unpinnedImages")]
    pub unpinned_images: Vec<String>,
    /// Helm values.
    #[serde(default, skip_serializing_if = "Values::is_empty")]
    pub values: Values,
    /// A JSON Schema (draft 2020-12) over the values a person may set. Zeabur draws its form
    /// from it and writes what a person sets into the person's own layer, a `HelmChartConfig`
    /// with the release's name. `required` names a value a person sets before install.
    #[serde(default, skip_serializing_if = "Values::is_empty")]
    pub settings: Values,
    /// Values an installer makes once, at the first install, and writes into the person's layer,
    /// so they never change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated: Vec<Generated>,
    /// Settings that depend on how many nodes the cluster has, which Zeabur suggests writing
    /// into the person's layer when enough nodes are Ready.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<Suggestion>,
}

/// Values of a chart release that suit a cluster of `nodes` or more Ready nodes, which Zeabur
/// suggests writing into the person's layer.
///
/// Of a release's suggestions, Zeabur offers the one with the most `nodes` that the cluster has.
/// It offers none while the person's layer already holds that one, or one for more nodes, so it
/// never suggests going back to fewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    /// Its name in the release, which a person's dismissal remembers.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The fewest Ready nodes it suits.
    #[cfg_attr(feature = "schema", schemars(range(min = 2)))]
    pub nodes: u32,
    /// Values merged over the person's layer: a mapping merges key by key, anything else
    /// replaces. It holds no `null`, since a suggestion only sets values, and passes the
    /// release's `settings`.
    #[cfg_attr(feature = "schema", schemars(extend("minProperties" = 1)))]
    pub values: Values,
    /// Why, in one plain sentence in English.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::LINE)))]
    pub reason: String,
    /// The reason in other languages.
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<SuggestionLocale>,
}

/// A suggestion's reason in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SuggestionLocale {
    /// One line.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::LINE)))]
    pub reason: String,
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
#[serde(rename_all = "camelCase")]
pub struct ManifestRelease {
    /// Its name in the file.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The namespace it installs into.
    pub namespace: String,
    /// Skip it when these CRDs exist.
    #[serde(default)]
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

/// A release of objects written in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct InlineRelease {
    /// Its name in the file.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The namespace it installs into.
    pub namespace: String,
    /// Skip it when these CRDs exist.
    #[serde(default)]
    pub skip_if_present: Vec<String>,
    /// The objects, as YAML.
    pub manifests: String,
}

/// A value of a chart release that an installer makes once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Generated {
    /// Where it goes in the release's values: a dotted path, where a number indexes a list.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::VALUES_PATH)))]
    pub path: String,
    /// How an installer makes it.
    pub generate: Generate,
}

/// A Secret key an installer creates before the releases.
///
/// With `required`, a person gives the value. With `generate`, the installer makes it. With
/// neither, a person may give it, and the installer otherwise creates the key empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("not" = {"properties": {"required": {"const": true}}, "required": ["required", "generate"]})))]
pub struct Secret {
    /// The Secret key.
    #[expect(
        clippy::struct_field_names,
        reason = "the key is secretRef, as everywhere else in the format"
    )]
    #[cfg_attr(feature = "schema", schemars(extend("required" = ["namespace"])))]
    pub secret_ref: SecretRef,
    /// What it is, in English.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub description: String,
    /// A person gives the value before install.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// How an installer makes the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generate: Option<Generate>,
}

/// Values a component adds to a release of another component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Contribution {
    /// The release that receives them.
    pub target: ReleaseRef,
    /// Helm values.
    pub values: Values,
}

/// A release of a component.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReleaseRef {
    /// The component's id.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::ID)))]
    pub component: String,
    /// The release's name in its file.
    pub release: String,
}

/// How to recognise an existing installation. Any one match means it is there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("minProperties" = 1)))]
pub struct Detection {
    /// `CustomResourceDefinition` names.
    #[serde(default)]
    pub crds: Vec<String>,
    /// `APIService` names.
    #[serde(default)]
    pub api_services: Vec<String>,
    /// `GatewayClass` controller names.
    #[serde(default)]
    pub gateway_controllers: Vec<String>,
    /// `IngressClass` controller names.
    #[serde(default)]
    pub ingress_controllers: Vec<String>,
    /// CSI drivers of the `PersistentVolumes` it provides.
    #[serde(default)]
    pub csi_drivers: Vec<String>,
    /// Helm chart names.
    #[serde(default)]
    pub helm_charts: Vec<String>,
    /// Add-ons of a distribution that install the same upstream.
    #[serde(default)]
    pub addons: Vec<Addon>,
    /// Workloads whose labels show the upstream.
    #[serde(default)]
    pub workloads: Vec<DetectedWorkload>,
}

impl Detection {
    /// The names of the add-ons that `distribution` packages.
    pub fn addons_on(&self, distribution: Distribution) -> impl Iterator<Item = &str> {
        self.addons
            .iter()
            .filter(move |a| a.distribution == distribution)
            .map(|a| a.name.as_str())
    }
}

/// An add-on of a distribution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Addon {
    /// The distribution.
    pub distribution: Distribution,
    /// The name of its `HelmChart` in `kube-system`.
    pub name: String,
}

/// A workload whose labels show the upstream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct DetectedWorkload {
    /// Its kind.
    pub kind: WorkloadKind,
    /// Labels that must all be there with these values.
    pub labels: BTreeMap<String, String>,
}

/// A read-only check of an installed component.
///
/// The objects of `resource` are ready when kstatus [kstatus] finds them `Current`. kstatus
/// counts an object as `Current` when it has none of the conditions kstatus knows, so a check of
/// such a kind, such as `APIService` or `GatewayClass`, names its `condition`.
///
/// [kstatus]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/README.md
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("if" = {"properties": {"resource": {"properties": {"kind": {"enum": ["APIService", "GatewayClass"]}}}}}, "then" = {"required": ["condition"]})))]
pub struct Health {
    /// Its name.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The objects to wait for.
    pub resource: HealthResource,
    /// The condition that must be `True` on each object, in place of kstatus, for a kind whose
    /// readiness kstatus cannot judge.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::CONDITION_NAME)))]
    pub condition: Option<String>,
    /// How long to wait, such as `60s`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::TIMEOUT)))]
    pub timeout: String,
    /// What to do when the check fails, in English.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub advice: String,
}

/// The objects of one kind that a health check waits for: one by `name`, or those that
/// `selector` selects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("oneOf" = [{"required": ["name"]}, {"required": ["selector"]}])))]
pub struct HealthResource {
    /// Their API version, such as `apps/v1`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::API_VERSION)))]
    pub api_version: String,
    /// Their kind, such as `Deployment`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::KIND)))]
    pub kind: String,
    /// Their namespace, for a namespaced kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub namespace: Option<String>,
    /// The name of one object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub name: Option<String>,
    /// The labels of the objects. An empty selector selects every object, as in Kubernetes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<LabelSelector>,
}

impl HealthResource {
    /// The API group: the part of `apiVersion` before `/`, empty for the core group.
    #[must_use]
    pub fn group(&self) -> &str {
        self.api_version
            .rsplit_once('/')
            .map_or("", |(group, _)| group)
    }

    /// The version: the part of `apiVersion` after `/`.
    #[must_use]
    pub fn version(&self) -> &str {
        self.api_version
            .rsplit_once('/')
            .map_or(self.api_version.as_str(), |(_, version)| version)
    }
}

/// A Kubernetes label selector [label-selector]. The requirements of both fields must all hold.
///
/// [label-selector]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/label-selector/
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LabelSelector {
    /// Labels that must have these values.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub match_labels: BTreeMap<String, String>,
    /// Requirements on labels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub match_expressions: Vec<LabelSelectorRequirement>,
}

impl LabelSelector {
    /// The selector as `kubectl -l` and the `labelSelector` query parameter write it, such as
    /// `app=web,tier in (api,db),!legacy`. Empty when it selects every object.
    #[must_use]
    pub fn query(&self) -> String {
        let labels = self.match_labels.iter().map(|(k, v)| format!("{k}={v}"));
        let expressions = self.match_expressions.iter().map(|r| {
            let values = r.values.join(",");
            match r.operator {
                SelectorOperator::In => format!("{} in ({values})", r.key),
                SelectorOperator::NotIn => format!("{} notin ({values})", r.key),
                SelectorOperator::Exists => r.key.clone(),
                SelectorOperator::DoesNotExist => format!("!{}", r.key),
            }
        });
        labels.chain(expressions).collect::<Vec<_>>().join(",")
    }
}

/// One requirement of a label selector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("if" = {"properties": {"operator": {"enum": ["In", "NotIn"]}}}, "then" = {"required": ["values"], "properties": {"values": {"minItems": 1}}}, "else" = {"properties": {"values": {"maxItems": 0}}})))]
pub struct LabelSelectorRequirement {
    /// The label key.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub key: String,
    /// How the label relates to `values`.
    pub operator: SelectorOperator,
    /// The values, for `In` and `NotIn`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
}

/// The operator of a label selector requirement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum SelectorOperator {
    /// The label has one of the values.
    In,
    /// The label is absent or has none of the values.
    NotIn,
    /// The label is present.
    Exists,
    /// The label is absent.
    DoesNotExist,
}

/// The prefix of the releases that [`default_accounts`] adds.
pub const DEFAULT_ACCOUNT_PREFIX: &str = "default-account-";

/// One release per namespace of `component` outside `kube-system`, with a default
/// `ServiceAccount` that mounts no token.
///
/// A pod that names no account then reaches nothing in the API. An installer applies them before
/// the component's own releases.
#[must_use]
pub fn default_accounts(component: &Component) -> Vec<Release> {
    let mut namespaces: Vec<&str> = Vec::new();
    for release in &component.releases {
        let Some(namespace) = release.namespace() else {
            continue;
        };
        if namespace != "kube-system" && !namespaces.contains(&namespace) {
            namespaces.push(namespace);
        }
    }
    namespaces
        .into_iter()
        .map(|namespace| {
            Release::Inline(InlineRelease {
                name: format!("{DEFAULT_ACCOUNT_PREFIX}{namespace}"),
                namespace: namespace.to_owned(),
                skip_if_present: Vec::new(),
                manifests: default_account(namespace),
            })
        })
        .collect()
}

/// The `default` `ServiceAccount` of `namespace` with no token, as JSON, which is also YAML.
fn default_account(namespace: &str) -> String {
    let account = serde_json::json!({
        "apiVersion": "v1",
        "kind": "ServiceAccount",
        "metadata": {"name": "default", "namespace": namespace},
        "automountServiceAccountToken": false,
    });
    format!("{account}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_selector_reads_as_kubectl_writes_it() {
        let requirement = |key: &str, operator, values: &[&str]| LabelSelectorRequirement {
            key: key.to_owned(),
            operator,
            values: values.iter().map(|v| (*v).to_owned()).collect(),
        };
        let selector = LabelSelector {
            match_labels: BTreeMap::from([("app".to_owned(), "web".to_owned())]),
            match_expressions: vec![
                requirement("tier", SelectorOperator::In, &["api", "db"]),
                requirement("zone", SelectorOperator::NotIn, &["a"]),
                requirement("canary", SelectorOperator::Exists, &[]),
                requirement("legacy", SelectorOperator::DoesNotExist, &[]),
            ],
        };
        assert_eq!(
            selector.query(),
            "app=web,tier in (api,db),zone notin (a),canary,!legacy"
        );
        // An empty selector selects every object, as in Kubernetes.
        assert_eq!(LabelSelector::default().query(), "");
    }

    #[test]
    fn a_resource_splits_its_api_version() {
        let resource = |api_version: &str| HealthResource {
            api_version: api_version.to_owned(),
            kind: "Node".to_owned(),
            namespace: None,
            name: Some("n1".to_owned()),
            selector: None,
        };
        assert_eq!(resource("v1").group(), "");
        assert_eq!(resource("v1").version(), "v1");
        assert_eq!(resource("longhorn.io/v1beta2").group(), "longhorn.io");
        assert_eq!(resource("longhorn.io/v1beta2").version(), "v1beta2");
    }
}
