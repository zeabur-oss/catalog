//! Cases for clients of the template API.

use std::collections::BTreeMap;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::{Generate, Locales, Reference, SecretRef, Summary};
use crate::input::{InputLocale, InputValue, Patch, ValueSchema};
use crate::template::{Risk, RiskLocale};
use crate::values::Values;

/// A case of `conformance/template/` with only the fields the client reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(untagged, deny_unknown_fields)]
pub enum TemplateCase {
    /// A render and the objects it produces or the check it fails.
    Render {
        /// The rule the case checks.
        description: String,
        /// The template's id, its directory name.
        #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::ID)))]
        id: String,
        /// The fields of the published template that rendering reads.
        template: RenderTemplate,
        /// The contents of `manifests.yaml`.
        manifests: String,
        /// The values given to the renderer.
        options: Options,
        /// The expected objects or error.
        want: RenderWant,
    },
    /// The state of each requirement given a catalog release and API discovery.
    Requires {
        /// The rule the case checks.
        description: String,
        /// Component declarations with only the fields used for matching.
        components: Vec<Component>,
        /// Resources listed by discovery. Omission means discovery failed.
        #[serde(skip_serializing_if = "Option::is_none")]
        served: Option<Vec<Resource>>,
        /// The template's requirements.
        requires: Vec<Reference>,
        /// The expected state by component id or capability.
        #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"pattern": crate::schema::pattern::NAME})))]
        want: BTreeMap<String, State>,
    },
    /// The words a reader sees in a given language.
    Words {
        /// The rule the case checks.
        description: String,
        /// The reader's language as a BCP 47 tag.
        language: String,
        /// The text fields of `template.yaml`.
        template: WordsTemplate,
        /// The text after locale fallback.
        want: Words,
    },
}

/// The fields of a published template used for rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct RenderTemplate {
    /// The template's version.
    pub metadata: Metadata,
    /// The services it installs.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub services: Vec<Service>,
    /// The inputs it declares.
    #[serde(default)]
    pub inputs: Vec<RenderInput>,
}

/// The metadata used in object labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Metadata {
    /// The published version.
    pub version: String,
}

/// A service named by a render case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Service {
    /// The service name.
    pub name: String,
}

/// An input without its display text or group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RenderInput {
    /// The input name.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::INPUT)))]
    pub name: String,
    /// Whether deployment needs a value.
    #[serde(default)]
    pub required: bool,
    /// The type, constraints and default of the value.
    pub schema: ValueSchema,
    /// Changes to the objects in the manifests.
    #[serde(default)]
    pub patches: Vec<Patch>,
    /// How the installer generates the value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generate: Option<Generate>,
    /// Where the generated value goes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<SecretRef>,
}

/// Options for one render.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Options {
    /// The namespace to install into.
    pub namespace: String,
    /// Values by input name. Omission means no values were given.
    #[serde(default)]
    pub inputs: BTreeMap<String, InputValue>,
}

/// The objects or the check the options fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(untagged, deny_unknown_fields)]
pub enum RenderWant {
    /// A successful render.
    Objects {
        /// The objects in the order of `manifests.yaml`.
        objects: Vec<Values>,
        /// Names of Secrets holding generated inputs, in name order.
        #[serde(skip_serializing_if = "Option::is_none")]
        secrets: Option<Vec<String>>,
    },
    /// A rejected render.
    Error {
        /// The check that failed.
        error: RenderError,
    },
}

/// A render error a caller can correct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(tag = "code", rename_all = "kebab-case", deny_unknown_fields)]
pub enum RenderError {
    /// The namespace is invalid.
    InvalidNamespace {},
    /// The caller supplied a generated value.
    GeneratedInput {
        /// The generated input.
        input: String,
    },
    /// A required value is missing.
    MissingInput {
        /// The missing input.
        input: String,
    },
    /// A value fails its schema.
    InvalidValue {
        /// The input with the invalid value.
        input: String,
    },
    /// The template declares no such input.
    UnknownInput {
        /// The unrecognized name.
        input: String,
    },
}

/// What matching reads of a component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Component {
    /// Its directory name.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::ID)))]
    pub id: String,
    /// What it provides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provides: Option<Provides>,
    /// How discovery identifies it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detection: Option<Detection>,
}

/// The capability used for matching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Provides {
    /// The capability name.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
}

/// The part of detection visible to API discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Detection {
    /// CRD names in `resource.group` form.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(inner(regex(pattern = r"^[a-z0-9-]+\.[a-z0-9.-]+$")))
    )]
    pub crds: Vec<String>,
}

/// A resource served by the API server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Resource {
    /// The API group.
    pub group: String,
    /// The plural resource name.
    pub resource: String,
}

/// The state of a requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Discovery found a match.
    Installed,
    /// Discovery ruled out a match.
    Missing,
    /// Discovery cannot decide.
    Unknown,
}

/// Text blocks of a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct WordsTemplate {
    /// The security summary and risks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security: Option<Security>,
    /// The input labels and descriptions.
    #[serde(default)]
    pub inputs: Vec<InputWords>,
}

/// Security text with optional translations and risks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Security {
    /// The English summary.
    pub summary: String,
    /// The summary in other languages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locales: Option<Locales<Summary>>,
    /// Risks in template order.
    #[serde(default)]
    pub risks: Vec<Risk>,
}

/// An input's text in each language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct InputWords {
    /// The input name.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::INPUT)))]
    pub name: String,
    /// The English label and description.
    #[serde(flatten)]
    pub english: InputLocale,
    /// The same text in other languages.
    pub locales: Locales<InputLocale>,
}

/// The words shown to the reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Words {
    /// The security summary.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Risks in template order.
    #[serde(default)]
    pub risks: Vec<RiskLocale>,
    /// Labels and descriptions by input name.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"pattern": crate::schema::pattern::INPUT})))]
    pub inputs: BTreeMap<String, InputLocale>,
}
