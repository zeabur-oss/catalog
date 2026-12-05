//! `templates/<id>/template.yaml` [template-format]. Its objects are in `manifests.yaml` next to
//! it.
//!
//! [template-format]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/template-format.mdx

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::{
    ApiVersion, Architecture, Generate, LicenseUrls, Locales, PodSecurity, Reference, SecretRef,
    Summary,
};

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
    /// `catalog.zeabur.com/v2`.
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
    /// Values a person gives or the installer generates.
    #[serde(default)]
    pub inputs: Vec<Input>,
    /// A Job that sets the application up, and the objects that wait until it is complete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<Setup>,
    /// What it exposes and how its risks are mitigated.
    pub security: Security,
}

/// A Job of `manifests.yaml` that sets the application up, such as one that creates the
/// administrator, and the objects that an installer applies only after the Job is complete.
///
/// An installer applies the other objects first. When the Job has the condition `Complete` with
/// status `True` [job], it applies the `gates`. If the Job is already complete, as on a reinstall
/// or an update, it applies them at once.
///
/// [job]: https://kubernetes.io/docs/concepts/workloads/controllers/job/#job-termination-and-cleanup
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    /// The `metadata.name` of the Job.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::SECRET_NAME)))]
    pub job: String,
    /// The objects to apply after the Job is complete, such as the Ingress or `HTTPRoute` that
    /// makes the application public.
    #[cfg_attr(feature = "schema", schemars(length(min = 1), extend("uniqueItems" = true)))]
    pub gates: Vec<ObjectRef>,
}

/// An object of `manifests.yaml`, by its `apiVersion`, `kind` and `metadata.name`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "TemplateObjectRef"))]
#[serde(rename_all = "camelCase")]
pub struct ObjectRef {
    /// Its API version, such as `networking.k8s.io/v1`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::API_VERSION)))]
    pub api_version: String,
    /// Its kind, such as `Ingress`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::KIND)))]
    pub kind: String,
    /// Its `metadata.name`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::SECRET_NAME)))]
    pub name: String,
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
    /// Whether this reader can install it: the pod security level of every service and the
    /// `generate` type of every required input without a default are known. One it cannot
    /// install is not offered.
    #[must_use]
    pub fn known(&self) -> bool {
        !self
            .services
            .iter()
            .any(|s| s.pod_security == PodSecurity::Unknown)
            && !self
                .template
                .inputs
                .iter()
                .any(|i| i.required && i.default.is_none() && i.generate == Some(Generate::Unknown))
    }

    /// Whether a service routes a domain, so a render needs a domain and a `ClusterIssuer`.
    #[must_use]
    pub fn routes_domain(&self) -> bool {
        self.services.iter().any(|s| !s.domains.is_empty())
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
    /// The most restrictive level its pods meet.
    #[cfg_attr(feature = "schema", schemars(extend("enum" = ["restricted", "baseline"])))]
    pub pod_security: PodSecurity,
    /// The ports of the Services that select its pods.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<Port>,
    /// The requests and limits of its containers, summed.
    pub resources: ServiceResources,
    /// The hosts of the Ingresses and `HTTPRoute` objects that route to its Services, with
    /// template fields such as `{{ .Domain }}`; rendering then needs a domain and a
    /// `ClusterIssuer`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(inner(length(min = 1))))]
    pub domains: Vec<String>,
}

/// A named port of a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Port {
    /// Its name.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub name: String,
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

/// A value the person installing gives, or the installer generates into a Secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "TemplateInput"))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("oneOf" = [{"not": {"anyOf": [{"required": ["required"]}, {"required": ["default"]}]}, "required": ["generate", "secretRef"]}, {"not": {"anyOf": [{"required": ["generate"]}, {"required": ["secretRef"]}]}, "required": ["required", "label", "locales"]}])))]
pub struct Input {
    /// Its name, camelCase.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::INPUT)))]
    pub name: String,
    /// What it is, in English.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub description: String,
    /// A short name for the field, in English.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(length(max = 40)))]
    pub label: Option<String>,
    /// The label and description in other languages.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<InputLocale>,
    /// How the installer makes it.
    #[serde(default)]
    pub generate: Option<Generate>,
    /// A deploy needs a value.
    #[serde(default)]
    pub required: bool,
    /// The value when a deploy does not give it.
    #[serde(default)]
    pub default: Option<String>,
    /// The Secret key in the template's namespace that a generated value is stored in.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(extend("not" = {"required": ["namespace"]})))]
    pub secret_ref: Option<SecretRef>,
    /// What the value must match.
    pub validation: Validation,
}

/// An input's label and description in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct InputLocale {
    /// A short name for the field.
    #[cfg_attr(feature = "schema", schemars(length(max = 40)))]
    pub label: String,
    /// What it is.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub description: String,
}

/// What an input's value must match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Validation {
    /// A regular expression the whole value matches.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub pattern: String,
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
    /// Services with no sign-in or key of their own.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub unauthenticated: Vec<String>,
    /// Services whose pods run at the `baseline` Pod Security level, by the `metadata.name` of
    /// their Deployment or StatefulSet. The pods of all other services run at `restricted`. A risk
    /// tells why the service needs the lower level.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(extend("uniqueItems" = true)))]
    pub baseline: Vec<String>,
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
