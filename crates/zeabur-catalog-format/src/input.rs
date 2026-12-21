//! Inputs of a template or of an inline component release, and how their values patch the
//! objects.
//!
//! The objects are plain Kubernetes YAML whose fields hold working values. A value a deploy gives
//! replaces `$value` in each [`Patch`] of its input, and the patches apply to the objects as
//! [JSON Patch][rfc6902]. An input without a value applies no patch, so the objects keep what
//! the file says, and the schema's `default` is that value.
//!
//! [rfc6902]: https://www.rfc-editor.org/rfc/rfc6902
#![expect(
    clippy::disallowed_types,
    reason = "the objects and a patch's values are JSON of any kind, custom resources included"
)]

use std::collections::BTreeMap;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::{Generate, Locales, SecretRef};

/// A value the person installing gives, or the installer generates.
///
/// A given input has a label and is shown; its value goes through its patches, or into its
/// `secretRef`. A generated input is made once and never shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend(
    "if" = {"required": ["generate"]},
    "then" = {"not": {"anyOf": [{"required": ["required"]}, {"required": ["group"]}]}},
    "else" = {"required": ["label", "locales"], "anyOf": [{"required": ["patches"]}, {"required": ["secretRef"]}]}
)))]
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
    /// The `name` of the template's group that a form shows it in. Absent puts it in the first
    /// block, before the groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::INPUT)))]
    pub group: Option<String>,
    /// How the installer makes it.
    #[serde(default)]
    pub generate: Option<Generate>,
    /// A deploy needs a value.
    #[serde(default)]
    pub required: bool,
    /// The Secret key the value is stored in. A project app's Secret is in its namespace; a
    /// cluster app's names its namespace.
    #[serde(default)]
    pub secret_ref: Option<SecretRef>,
    /// What a value is.
    pub schema: ValueSchema,
    /// What a value changes in the releases.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<Patch>,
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

/// The JSON Schema of an input's value: the keywords of [JSON Schema 2020-12][validation] that
/// a form shows.
///
/// [validation]: https://json-schema.org/draft/2020-12/json-schema-validation
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ValueSchema {
    /// `string`, `integer`, `boolean`, or `array` of one of them.
    #[serde(rename = "type")]
    pub kind: ValueType,
    /// The schema of each item of an `array`: a string, integer or boolean.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Box<Self>>,
    /// What a string names. `namespace` lets a form pick a namespace of the cluster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
    /// The values it may take, in the order a form lists them.
    #[serde(default, rename = "enum", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub choices: Option<Vec<Scalar>>,
    /// A regular expression a string matches, in the syntax that
    /// [every client reads the same way][template-clients].
    ///
    /// [template-clients]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/template-clients.mdx
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub pattern: Option<String>,
    /// The most characters a string has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u32>,
    /// The smallest integer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum: Option<i64>,
    /// The largest integer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum: Option<i64>,
    /// The value the objects hold when a deploy gives none: a list for an `array` input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Answer>,
}

/// The JSON type of an input's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ValueType {
    /// A JSON string.
    String,
    /// A JSON number without a fraction.
    Integer,
    /// `true` or `false`.
    Boolean,
    /// A JSON array of `items`.
    Array,
}

/// What a string input names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// A namespace of the cluster, an RFC 1123 label.
    Namespace,
}

/// The value of an input.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(untagged)]
pub enum Scalar {
    /// `true` or `false`.
    Boolean(bool),
    /// An integer.
    Integer(i64),
    /// A string.
    String(String),
}

impl Scalar {
    /// The JSON type of the value.
    #[must_use]
    pub const fn kind(&self) -> ValueType {
        match self {
            Self::Boolean(_) => ValueType::Boolean,
            Self::Integer(_) => ValueType::Integer,
            Self::String(_) => ValueType::String,
        }
    }

    /// An empty string: no value.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        matches!(self, Self::String(s) if s.is_empty())
    }
}

impl std::fmt::Display for Scalar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Boolean(b) => write!(f, "{b}"),
            Self::Integer(i) => write!(f, "{i}"),
            Self::String(s) => f.write_str(s),
        }
    }
}

/// A value of an input: a scalar, or a list of scalars for an `array` input.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(untagged)]
pub enum Answer {
    /// A string, integer or boolean.
    Scalar(Scalar),
    /// The items of an `array` input.
    List(Vec<Scalar>),
}

impl std::fmt::Display for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Scalar(value) => value.fmt(f),
            Self::List(items) => {
                let items: Vec<String> = items.iter().map(ToString::to_string).collect();
                write!(f, "[{}]", items.join(", "))
            }
        }
    }
}

impl ValueSchema {
    /// Why `answer` does not fit the schema: a list fits an `array` whose `items` each item fits.
    #[must_use]
    pub fn answer_problem(&self, answer: &Answer) -> Option<ValueProblem> {
        match (answer, &self.items) {
            (Answer::Scalar(value), _) => self.problem(value),
            (Answer::List(items), Some(schema)) if self.kind == ValueType::Array => {
                items.iter().find_map(|item| schema.problem(item))
            }
            (Answer::List(_), _) => Some(ValueProblem::Type(self.kind)),
        }
    }

    /// Reads `text`, as a command line or a form gives it, as a value of this type.
    ///
    /// # Errors
    ///
    /// The text is no value of the type.
    pub fn parse(&self, text: &str) -> Result<Scalar, ValueProblem> {
        match self.kind {
            ValueType::String => Ok(Scalar::String(text.to_owned())),
            ValueType::Integer => text
                .parse()
                .map(Scalar::Integer)
                .map_err(|_err| ValueProblem::Type(ValueType::Integer)),
            ValueType::Boolean => text
                .parse()
                .map(Scalar::Boolean)
                .map_err(|_err| ValueProblem::Type(ValueType::Boolean)),
            ValueType::Array => Err(ValueProblem::Type(ValueType::Array)),
        }
    }

    /// Why `value` does not fit the schema. A pattern that does not compile does not match.
    #[must_use]
    pub fn problem(&self, value: &Scalar) -> Option<ValueProblem> {
        if value.kind() != self.kind {
            return Some(ValueProblem::Type(self.kind));
        }
        if let Some(choices) = &self.choices
            && !choices.contains(value)
        {
            return Some(ValueProblem::Choice);
        }
        match value {
            Scalar::String(s) => {
                if self
                    .max_length
                    .is_some_and(|max| s.chars().count() > max as usize)
                {
                    return Some(ValueProblem::Length);
                }
                if let Some(pattern) = &self.pattern
                    && !regex::Regex::new(pattern).is_ok_and(|r| r.is_match(s))
                {
                    return Some(ValueProblem::Pattern);
                }
            }
            Scalar::Integer(i) => {
                if self.minimum.is_some_and(|min| *i < min)
                    || self.maximum.is_some_and(|max| *i > max)
                {
                    return Some(ValueProblem::Range);
                }
            }
            Scalar::Boolean(_) => {}
        }
        None
    }
}

/// Why a value does not fit an input's schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ValueProblem {
    /// It is of another type.
    #[error("it is not of the type {0:?}")]
    Type(ValueType),
    /// `enum` does not list it.
    #[error("it is not one of the choices")]
    Choice,
    /// It is longer than `maxLength`.
    #[error("it is too long")]
    Length,
    /// It does not match `pattern`.
    #[error("it does not match the pattern")]
    Pattern,
    /// It is below `minimum` or above `maximum`.
    #[error("it is out of range")]
    Range,
}

/// JSON Patch operations on one object, or on the values of a Helm release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_field_names,
    reason = "the file's key is `patch`, as JSON Patch names it"
)]
pub struct Patch {
    /// The release, by its name. An app with one release leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::NAME)))]
    pub release: Option<String>,
    /// The object, as the file writes it. Absent for a Helm release: the patch then changes
    /// the release's `values`, before Helm merges anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// The operations. A `value` of `$value` stands for the input's value.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub patch: Vec<Operation>,
}

/// An object of the file, by its `apiVersion`, `kind` and `metadata.name`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Target {
    /// The API group; absent for the core group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The API version; absent for any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The kind.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::KIND)))]
    pub kind: String,
    /// `metadata.name`.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub name: String,
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.group {
            Some(group) => write!(f, "{}.{group}/{}", self.kind, self.name),
            None => write!(f, "{}/{}", self.kind, self.name),
        }
    }
}

/// The word in a patch that stands for the input's value.
pub const VALUE: &str = "$value";

/// A JSON Patch operation, as [RFC 6902][rfc6902] writes it.
///
/// [rfc6902]: https://www.rfc-editor.org/rfc/rfc6902#section-4
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Operation {
    /// Adds `value` at `path`, or sets the member there.
    Add {
        /// A JSON Pointer.
        path: String,
        /// The value.
        value: serde_json::Value,
    },
    /// Removes what is at `path`.
    Remove {
        /// A JSON Pointer.
        path: String,
    },
    /// Replaces what is at `path` with `value`.
    Replace {
        /// A JSON Pointer.
        path: String,
        /// The value.
        value: serde_json::Value,
    },
    /// Moves what is at `from` to `path`.
    Move {
        /// A JSON Pointer.
        from: String,
        /// A JSON Pointer.
        path: String,
    },
    /// Copies what is at `from` to `path`.
    Copy {
        /// A JSON Pointer.
        from: String,
        /// A JSON Pointer.
        path: String,
    },
    /// Holds only when `path` holds `value`.
    Test {
        /// A JSON Pointer.
        path: String,
        /// The value.
        value: serde_json::Value,
    },
}

/// Why the objects do not take the values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApplyError {
    /// A required input has no value.
    #[error("The input {0} is required.")]
    Missing(String),
    /// A value was given for a generated input.
    #[error("The input {0} is generated into a Secret; do not give it.")]
    Generated(String),
    /// A value was given for an input that does not exist.
    #[error("There is no input {0}.")]
    Unknown(String),
    /// A value does not fit the input's schema.
    #[error("The value of {input} is wrong: {problem}.")]
    Value {
        /// The input.
        input: String,
        /// What is wrong.
        problem: ValueProblem,
    },
    /// A patch names no object; it changes the values of a Helm release, which these objects
    /// are not.
    #[error("The input {0} patches the values of a Helm release, not these objects.")]
    Untargeted(String),
    /// A patch names no object, or more than one.
    #[error("The input {input} patches {target}, which the objects do not hold once.")]
    Target {
        /// The input.
        input: String,
        /// The object.
        target: Box<Target>,
    },
    /// An operation does not apply.
    #[error("The input {input} does not patch {target}: {detail}")]
    Patch {
        /// The input.
        input: String,
        /// The object.
        target: Box<Target>,
        /// What JSON Patch says.
        detail: String,
    },
}

impl ApplyError {
    /// The input this error names.
    #[must_use]
    pub fn input(&self) -> &str {
        match self {
            Self::Missing(input)
            | Self::Generated(input)
            | Self::Unknown(input)
            | Self::Untargeted(input)
            | Self::Value { input, .. }
            | Self::Target { input, .. }
            | Self::Patch { input, .. } => input,
        }
    }

    /// The file is wrong, not the values.
    #[must_use]
    pub const fn is_internal(&self) -> bool {
        matches!(
            self,
            Self::Untargeted(_) | Self::Target { .. } | Self::Patch { .. }
        )
    }
}

/// The `apiVersion`, `kind` and `metadata.name` of an object.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head {
    #[serde(default)]
    api_version: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    metadata: HeadMetadata,
}

#[derive(Debug, Default, Deserialize)]
struct HeadMetadata {
    #[serde(default)]
    name: String,
}

impl Target {
    /// Whether `object` is this object.
    fn matches(&self, object: &serde_json::Value) -> bool {
        let Ok(head) = Head::deserialize(object) else {
            return false;
        };
        let (group, version) = match head.api_version.rsplit_once('/') {
            Some((group, version)) => (Some(group), version),
            None => (None, head.api_version.as_str()),
        };
        head.kind == self.kind
            && head.metadata.name == self.name
            && group == self.group.as_deref()
            && self.version.as_deref().is_none_or(|v| v == version)
    }
}

/// The Secret of each generated input, by the name its `secretRef` gives, with the name it has
/// once the values apply.
pub type SecretNames = BTreeMap<String, String>;

/// The Secrets of the generated inputs as objects a patch can target: `apiVersion: v1`,
/// `kind: Secret` and the name of each `secretRef`.
#[must_use]
pub fn generated_secrets(inputs: &[Input]) -> Vec<serde_json::Value> {
    let names: std::collections::BTreeSet<&str> = inputs
        .iter()
        .filter_map(|i| i.secret_ref.as_ref())
        .map(|s| s.name.as_str())
        .collect();
    names
        .into_iter()
        .map(|name| serde_json::json!({"apiVersion": "v1", "kind": "Secret", "metadata": {"name": name}}))
        .collect()
}

/// Applies the patches of each input that `values` gives a value to, in the order of `inputs`.
///
/// An input without a value, or with an empty string, applies nothing. Each target names the
/// object as the file writes it, before any patch, or the Secret of a generated input
/// ([`generated_secrets`]), whose name a patch may change.
///
/// # Errors
///
/// A value is missing, unknown or wrong, or a patch does not apply.
pub fn apply(
    objects: &mut [serde_json::Value],
    inputs: &[Input],
    values: &BTreeMap<String, Scalar>,
) -> Result<SecretNames, ApplyError> {
    let mut secrets = generated_secrets(inputs);
    if let Some(unknown) = values
        .keys()
        .find(|k| !inputs.iter().any(|i| &i.name == *k))
    {
        return Err(ApplyError::Unknown(unknown.clone()));
    }
    let mut work = Vec::new();
    for input in inputs {
        let value = values.get(&input.name).filter(|v| !v.is_empty());
        if input.generate.is_some() {
            if value.is_some() {
                return Err(ApplyError::Generated(input.name.clone()));
            }
            continue;
        }
        let Some(value) = value else {
            if input.required {
                return Err(ApplyError::Missing(input.name.clone()));
            }
            continue;
        };
        if let Some(problem) = input.schema.problem(value) {
            return Err(ApplyError::Value {
                input: input.name.clone(),
                problem,
            });
        }
        for patch in &input.patches {
            let Some(at) = &patch.target else {
                return Err(ApplyError::Untargeted(input.name.clone()));
            };
            let found = match (target(objects, at), target(&secrets, at)) {
                (Some(index), None) => Some(Found::Object(index)),
                (None, Some(index)) => Some(Found::Secret(index)),
                _ => None,
            };
            let found = found.ok_or_else(|| ApplyError::Target {
                input: input.name.clone(),
                target: Box::new(at.clone()),
            })?;
            work.push((input, patch, at, found, value));
        }
    }
    for (input, patch, at, found, value) in work {
        let object = match found {
            Found::Object(index) => objects.get_mut(index),
            Found::Secret(index) => secrets.get_mut(index),
        };
        let Some(object) = object else {
            continue;
        };
        let operations = with_value(&patch.patch, value).map_err(|e| ApplyError::Patch {
            input: input.name.clone(),
            target: Box::new(at.clone()),
            detail: e.to_string(),
        })?;
        json_patch::patch(object, &operations).map_err(|e| ApplyError::Patch {
            input: input.name.clone(),
            target: Box::new(at.clone()),
            detail: e.to_string(),
        })?;
    }
    Ok(generated_secrets(inputs)
        .iter()
        .map(name_of)
        .zip(secrets.iter().map(name_of))
        .collect())
}

/// Where a patch applies: an object of the file, or the Secret of a generated input.
#[derive(Debug, Clone, Copy)]
enum Found {
    Object(usize),
    Secret(usize),
}

fn name_of(object: &serde_json::Value) -> String {
    Head::deserialize(object).map_or_else(|_| String::new(), |h| h.metadata.name)
}

/// The index of the one object that `target` names.
#[must_use]
pub fn target(objects: &[serde_json::Value], target: &Target) -> Option<usize> {
    let mut found = objects
        .iter()
        .enumerate()
        .filter(|(_, o)| target.matches(o))
        .map(|(i, _)| i);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// `operations` with each `value` of [`VALUE`] set to `value`, and [`VALUE`] inside a longer
/// string `value` set to its text.
fn with_value(
    operations: &[Operation],
    value: &Scalar,
) -> Result<json_patch::Patch, serde_json::Error> {
    let text = value.to_string();
    let value = serde_json::to_value(value)?;
    let operations: Vec<Operation> = operations
        .iter()
        .cloned()
        .map(|mut operation| {
            if let Operation::Add { value: v, .. }
            | Operation::Replace { value: v, .. }
            | Operation::Test { value: v, .. } = &mut operation
            {
                match v.as_str() {
                    Some(VALUE) => v.clone_from(&value),
                    Some(held) if held.contains(VALUE) => {
                        *v = serde_json::Value::from(held.replace(VALUE, &text));
                    }
                    _ => {}
                }
            }
            operation
        })
        .collect();
    serde_json::from_value(serde_json::to_value(operations)?)
}

/// What `value` of an operation holds when the input takes `default`: `$value` replaced.
#[must_use]
pub fn with_default(value: &serde_json::Value, default: &Answer) -> serde_json::Value {
    match value.as_str() {
        Some(VALUE) => serde_json::to_value(default).unwrap_or_default(),
        Some(text) => serde_json::Value::from(text.replace(VALUE, &default.to_string())),
        None => value.clone(),
    }
}

/// The first path that `operations` replace with `$value` where `held` does not hold `default`,
/// or holds nothing.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "a JSON Pointer of a patch reads objects and values of any shape"
)]
pub fn default_mismatch<'a>(
    operations: &'a [Operation],
    default: &Answer,
    held: &serde_json::Value,
) -> Option<&'a str> {
    operations.iter().find_map(|operation| match operation {
        Operation::Replace { path, value }
            if value.as_str().is_some_and(|v| v.contains(VALUE))
                && held.pointer(path) != Some(&with_default(value, default)) =>
        {
            Some(path.as_str())
        }
        Operation::Add { .. }
        | Operation::Remove { .. }
        | Operation::Replace { .. }
        | Operation::Move { .. }
        | Operation::Copy { .. }
        | Operation::Test { .. } => None,
    })
}
