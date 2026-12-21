//! `apps/<id>/app.yaml`, `catalog.zeabur.com/v4` `kind: App`: one format for what a cluster
//! administrator installs once and what a project member installs into a namespace.
//!
//! An app has four layers. `values` holds the catalog's defaults, `schema.json` next to it checks
//! them, `form` picks the values a person sees, and `locales/<lang>.yaml` holds their words. The
//! namespaces of its releases give its [`Scope`].

use std::collections::BTreeMap;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::{
    Distribution, Encoding, LicenseUrls, Locales, PodSecurity, Reference, SecretRef, Summary,
};
use crate::component::{Contribution, Detection, Health, Provides, Resources};
use crate::placement::Placement;
use crate::template::Risk;
use crate::values::Values;

/// The `apiVersion` of an app file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AppApiVersion {
    /// `catalog.zeabur.com/v4`.
    #[serde(rename = "catalog.zeabur.com/v4")]
    V4,
}

/// The `kind` of an app file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AppKind {
    /// `App`.
    App,
}

/// One upstream project, installed once per cluster or into a namespace a person picks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct App {
    /// `catalog.zeabur.com/v4`.
    pub api_version: AppApiVersion,
    /// `App`.
    pub kind: AppKind,
    /// Its name, summary and licence.
    pub metadata: Metadata,
    /// The distributions it runs on and e2e tests it on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub distributions: Vec<Distribution>,
    /// The Kubernetes versions it supports, as a `SemVer` range like Helm's `kubeVersion`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub kube_version: Option<String>,
    /// The components installed before it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub requires: Vec<Reference>,
    /// The catalog's defaults. An app whose releases name a namespace keys them by the name of
    /// each chart release, as Helm keys the values of a subchart.
    #[serde(default, skip_serializing_if = "Values::is_empty")]
    pub values: Values,
    /// Values an installer makes once and keeps, by their path in `values`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::VALUES_PATH})))]
    pub generate: BTreeMap<String, Generated>,
    /// The values a person sees, in order.
    #[serde(default)]
    pub form: Form,
    /// The fields of the objects that each value is written to, by its path in `values`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::VALUES_PATH})))]
    pub targets: BTreeMap<String, Vec<Target>>,
    /// What it installs, in order.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub releases: Vec<Release>,
    /// What it offers other software in the cluster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provides: Option<Provides>,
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
    /// Values it adds to releases of other apps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contributes: Vec<Contribution>,
    /// How to recognise an existing installation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detection: Option<Detection>,
    /// What it exposes, what its RBAC lets it do, and what its namespaces must allow.
    pub security: Security,
    /// Read-only checks of an installed app.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub health: Vec<Health>,
    /// What the upstream keeps on uninstall.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leftovers: Vec<String>,
    /// Where the objects of its kinds belong in a project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placement: Vec<Placement>,
}

/// Where an app installs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Once per cluster: every release names its namespace. A second copy would collide with
    /// the first in those namespaces and in the names of its cluster-scoped objects.
    Cluster,
    /// Into the namespace a person picks, any number of times: no release names a namespace.
    Project,
}

impl App {
    /// The scope its releases' namespaces give. `None` when some releases name a namespace and
    /// some do not, which the check refuses.
    #[must_use]
    pub fn scope(&self) -> Option<Scope> {
        let mut namespaced = self.releases.iter().filter_map(Release::namespaced);
        let first = namespaced.next()?;
        let scope = if first {
            Scope::Cluster
        } else {
            Scope::Project
        };
        namespaced.all(|n| n == first).then_some(scope)
    }

    /// The release named `name`.
    #[must_use]
    pub fn release(&self, name: &str) -> Option<&Release> {
        self.releases.iter().find(|r| r.name() == Some(name))
    }
}

/// An app's name, summary, licence and docs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppMetadata"))]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    /// The name for people.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub name: String,
    /// What it gives, in one plain sentence.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::LINE)))]
    pub summary: String,
    /// The summary in other languages.
    #[serde(default, skip_serializing_if = "Locales::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<Summary>,
    /// An SPDX expression for the project, its images and charts.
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
    /// The upstream docs on how to use it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(url))]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::HTTPS)))]
    pub docs: Option<String>,
    /// The tag of its main image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub version: Option<String>,
}

/// What an app exposes and how its risks are mitigated, what its RBAC lets it do and what its
/// namespaces must allow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppSecurity"))]
#[serde(rename_all = "camelCase")]
pub struct Security {
    /// What it exposes and what its RBAC lets it do.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub summary: String,
    /// The summary in other languages.
    #[serde(default, skip_serializing_if = "Locales::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<Summary>,
    /// The level its namespaces need.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[expect(
        clippy::struct_field_names,
        reason = "the key is podSecurity, as in the v3 formats"
    )]
    pub pod_security: Option<PodSecurity>,
    /// Its risks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub risks: Vec<Risk>,
    /// Services with no sign-in or key of their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub unauthenticated: Vec<String>,
    /// Services whose pods run at the `baseline` Pod Security level, by the `metadata.name` of
    /// their Deployment or StatefulSet. A risk tells why the service needs the lower level.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub baseline: Vec<String>,
}

/// A value an installer makes once, at the first install, and keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(untagged)]
pub enum Generated {
    /// Random bytes.
    #[serde(rename_all = "camelCase")]
    Random {
        /// How many bytes, and how they are written.
        random: Random,
        /// The Secret key it is also written to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<SecretRef>,
    },
    /// A free address in the cluster's Service CIDR, for a Service's fixed `ClusterIP`.
    #[serde(rename_all = "camelCase")]
    ClusterIp {
        /// No settings.
        #[serde(rename = "clusterIP")]
        cluster_ip: ClusterIp,
        /// The Secret key it is also written to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<SecretRef>,
    },
}

impl Generated {
    /// The Secret key it is also written to.
    #[must_use]
    pub const fn secret(&self) -> Option<&SecretRef> {
        match self {
            Self::Random { secret, .. } | Self::ClusterIp { secret, .. } => secret.as_ref(),
        }
    }
}

/// Random bytes in an encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Random {
    /// How many, 12 to 64.
    #[cfg_attr(feature = "schema", schemars(range(min = 12, max = 64)))]
    pub bytes: u8,
    /// How they are written.
    pub encoding: Encoding,
}

/// A generated `ClusterIP` takes no settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(extend("additionalProperties" = false)))]
#[expect(
    clippy::empty_structs_with_brackets,
    reason = "the file writes it as an empty mapping, clusterIP: {}"
)]
pub struct ClusterIp {}

/// The values a person sees, in order, in blocks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Form {
    /// The blocks, in order, after the fields without a `group`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<FormGroup>,
    /// The values, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FormField>,
}

/// A block of the form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FormGroup {
    /// Its name, as a field's `group` and the locale key `groups.<name>` give it.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::INPUT)))]
    pub name: String,
}

/// A value of the form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FormField {
    /// Its path in `values`, dotted, with `\.` for a dot inside a key.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::VALUES_PATH)))]
    pub path: String,
    /// The block it shows in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::INPUT)))]
    pub group: Option<String>,
    /// A person sets it before install.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
}

/// The fields that a value is written to, as a target of a Kustomize replacement
/// [replacements]: the objects `select` matches, and `fieldPaths` in each.
///
/// A field path is dotted, with `\.` for a dot inside a key. `[name=<value>]` selects the item of
/// a list whose `name` is the value; a number selects an item by position, only in a list whose
/// items have no `name`.
///
/// [replacements]: https://kubectl.docs.kubernetes.io/references/kustomize/kustomization/replacements/
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Target {
    /// The objects.
    pub select: Select,
    /// The fields in each object.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    #[cfg_attr(feature = "schema", schemars(inner(length(min = 1))))]
    pub field_paths: Vec<String>,
}

/// The objects of a release that a target matches, by kind and name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Select {
    /// Their kind, such as `Ingress`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::KIND)))]
    pub kind: String,
    /// Their `metadata.name`.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub name: String,
}

/// One install step of an app, by its `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppRelease"))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Release {
    /// A Helm chart.
    Helm(HelmRelease),
    /// Objects in a file of the app, or in files downloaded from URLs.
    Manifest(ManifestRelease),
    /// Objects written in the file.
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

    /// The namespace it installs into. `None` for the namespace a person picks.
    #[must_use]
    pub fn namespace(&self) -> Option<&str> {
        match self {
            Self::Helm(r) => r.namespace.as_deref(),
            Self::Manifest(r) => r.namespace.as_deref(),
            Self::Inline(r) => r.namespace.as_deref(),
            Self::Unknown => None,
        }
    }

    /// Whether it names its namespace. `None` for a type this reader does not know.
    #[must_use]
    pub fn namespaced(&self) -> Option<bool> {
        match self {
            Self::Helm(_) | Self::Manifest(_) | Self::Inline(_) => Some(self.namespace().is_some()),
            Self::Unknown => None,
        }
    }
}

/// A release of a Helm chart. Its values are `values.<name>` of the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppHelmRelease"))]
#[serde(rename_all = "camelCase")]
pub struct HelmRelease {
    /// Its name in the file.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The namespace it installs into.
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
}

/// A release of objects in a file of the app, or in files downloaded from URLs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppManifestRelease"))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("oneOf" = [{"required": ["file"], "not": {"anyOf": [{"required": ["urls"]}, {"required": ["version"]}, {"required": ["urlDigests"]}]}}, {"required": ["urls", "version", "urlDigests"], "not": {"required": ["file"]}}])))]
pub struct ManifestRelease {
    /// Its name in the file.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The namespace it installs into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub namespace: Option<String>,
    /// Skip it when these CRDs exist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_if_present: Vec<String>,
    /// The file in the app's directory that holds the objects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::FILE)))]
    pub file: Option<String>,
    /// The URLs, with `{version}` for `version`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    #[cfg_attr(feature = "schema", schemars(inner(regex(pattern = crate::schema::pattern::VERSION_FIELD))))]
    pub urls: Vec<String>,
    /// The version of the files at `urls`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The `sha256:<hex>` digest of each file, in the order of `urls`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(inner(regex(pattern = crate::schema::pattern::DIGEST))))]
    pub url_digests: Vec<String>,
}

/// A release of objects written in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "AppInlineRelease"))]
#[serde(rename_all = "camelCase")]
pub struct InlineRelease {
    /// Its name in the file.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub name: String,
    /// The namespace it installs into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub namespace: Option<String>,
    /// Skip it when these CRDs exist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_if_present: Vec<String>,
    /// The objects, as YAML.
    pub manifests: String,
}

/// `apps/<id>/locales/<lang>.yaml`: the words of the form in one language, by the path of a
/// form field or `groups.<name>`.
pub type Locale = BTreeMap<String, LocaleText>;

/// The words of one form field or group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LocaleText {
    /// A short title.
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 40)))]
    pub label: String,
    /// What it sets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub description: Option<String>,
}

/// The locale key of the group `name`.
#[must_use]
pub fn group_key(name: &str) -> String {
    format!("groups.{name}")
}

/// The keys of a dotted path: split at each `.` outside `[…]`, with `\.` for a dot inside a
/// key.
#[must_use]
pub fn path_keys(path: &str) -> Vec<String> {
    let mut keys = vec![String::new()];
    let mut chars = path.chars();
    let mut bracket = false;
    while let Some(c) = chars.next() {
        let Some(key) = keys.last_mut() else {
            break;
        };
        match c {
            '\\' => key.extend(chars.next()),
            '[' if key.is_empty() => {
                bracket = true;
                key.push(c);
            }
            ']' if bracket => {
                bracket = false;
                key.push(c);
            }
            '.' if !bracket => keys.push(String::new()),
            _ => key.push(c),
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inline(namespace: Option<&str>) -> Release {
        Release::Inline(InlineRelease {
            name: "web".to_owned(),
            namespace: namespace.map(str::to_owned),
            skip_if_present: Vec::new(),
            manifests: String::new(),
        })
    }

    fn scope(releases: Vec<Release>) -> Option<Scope> {
        let app: App = serde_saphyr::from_str(
            "apiVersion: catalog.zeabur.com/v4\nkind: App\nmetadata: {name: Web, summary: A web \
             server., license: MIT, homepage: https://example.com}\nsecurity: {summary: \
             None.}\nreleases: []\n",
        )
        .unwrap();
        App { releases, ..app }.scope()
    }

    #[test]
    fn the_scope_comes_from_the_namespaces() {
        assert_eq!(scope(vec![inline(Some("web"))]), Some(Scope::Cluster));
        assert_eq!(scope(vec![inline(None)]), Some(Scope::Project));
        assert_eq!(scope(vec![inline(Some("web")), inline(None)]), None);
    }

    #[test]
    fn a_path_splits_at_dots_outside_escapes_and_brackets() {
        assert_eq!(path_keys("a.b.0"), ["a", "b", "0"]);
        assert_eq!(
            path_keys(r"metadata.annotations.cert-manager\.io/cluster-issuer"),
            ["metadata", "annotations", "cert-manager.io/cluster-issuer"]
        );
        assert_eq!(
            path_keys("spec.containers.[name=web.x].image"),
            ["spec", "containers", "[name=web.x]", "image"]
        );
    }
}
