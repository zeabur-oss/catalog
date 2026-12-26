//! `templates/<id>/template.yaml` [template-format]. Its objects are in `manifests.yaml` next to
//! it.
//!
//! [template-format]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/template-format.mdx

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::{ApiVersion, Architecture, Generate, Locales, Reference, Summary};
pub use crate::input::{Group, Input, InputLocale};

/// The `kind` of a template file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum TemplateKind {
    /// `Template`.
    Template,
}

/// One application that a project member installs into one namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Template {
    /// `catalog.zeabur.com/v4`.
    pub api_version: ApiVersion,
    /// `Template`.
    pub kind: TemplateKind,
    /// Its name, summary, version and docs.
    pub metadata: Metadata,
    /// The CPU architectures of the nodes it runs on, as the node label `kubernetes.io/arch`
    /// names them. Absent means every architecture the catalog tests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub architectures: Vec<Architecture>,
    /// The components the cluster must have.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub requires: Vec<Reference>,
    /// The blocks a form shows inputs in, in order, after the inputs without a `group`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    /// Values a person gives or the installer generates.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(extend("items" = {"allOf": [{"$ref": "#/$defs/Input"}], "properties": {
        "secretRef": {"not": {"required": ["namespace"]}},
        "patches": {"items": {"required": ["target"], "not": {"required": ["release"]}}}
    }})))]
    pub inputs: Vec<Input>,
    /// What it exposes and how its risks are mitigated.
    pub security: Security,
}

/// A template as `templates/<id>.json` publishes it: `template.yaml` with the services that
/// `manifests.yaml` gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "PublishedTemplate"))]
#[serde(rename_all = "camelCase")]
pub struct Published {
    /// `template.yaml`.
    #[serde(flatten)]
    pub template: Template,
    /// The workloads of `manifests.yaml`.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub services: Vec<Service>,
}

impl Published {
    /// Whether the reader knows every generator.
    #[must_use]
    pub fn known(&self) -> bool {
        !self
            .template
            .inputs
            .iter()
            .any(|i| i.generate == Some(Generate::Unknown))
    }
}

/// A template's name, summary, version and docs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "TemplateMetadata"))]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    /// The name for people.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub name: String,
    /// What the application is, in one plain sentence.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::LINE)))]
    pub summary: String,
    /// The summary in other languages.
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<Summary>,
    /// An SPDX expression for the application, its images and charts.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub license: String,
    /// The project's home page.
    #[cfg_attr(feature = "schema", schemars(url))]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::HTTP)))]
    pub homepage: String,
    /// The upstream docs on how to use the application.
    #[cfg_attr(feature = "schema", schemars(url))]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::HTTPS)))]
    pub docs: String,
    /// The tag of its main image.
    pub version: String,
}

/// A workload of `manifests.yaml`: a Deployment, a StatefulSet, or a database that an operator
/// runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Service {
    /// Its `metadata.name`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::SERVICE)))]
    #[cfg_attr(feature = "schema", schemars(length(max = 53)))]
    pub name: String,
    /// The ports of the Services that select its pods.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<Port>,
    /// The requests and limits of its containers, summed.
    pub resources: ServiceResources,
}

/// A port of a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Port {
    /// Its number.
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub port: u16,
}

/// The requests and limits of a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ServiceResources {
    /// What it requests.
    pub requests: CpuMemory,
    /// What it may use.
    pub limits: CpuMemory,
}

/// A CPU and a memory quantity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct CpuMemory {
    /// CPU, such as `50m`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::CPU)))]
    pub cpu: String,
    /// Memory, such as `64Mi`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::MEMORY)))]
    pub memory: String,
}

/// What a template exposes and how its risks are mitigated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "TemplateSecurity"))]
#[serde(rename_all = "camelCase")]
pub struct Security {
    /// What it exposes.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub summary: String,
    /// The summary in other languages.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<Summary>,
    /// Its risks.
    pub risks: Vec<Risk>,
}

/// A risk of a template and its mitigation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_field_names, reason = "the file's key is `risk`")]
pub struct Risk {
    /// The risk.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub risk: String,
    /// How it is mitigated.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub mitigation: String,
    /// Both in other languages.
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<RiskLocale>,
}

/// A risk and its mitigation in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RiskLocale {
    /// The risk.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub risk: String,
    /// How it is mitigated.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub mitigation: String,
}
