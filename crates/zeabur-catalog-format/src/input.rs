//! Inputs of a template or of a component, and how their values patch the objects or the
//! release's Helm values.
//!
//! The objects are plain Kubernetes YAML whose fields hold working values. A value a deploy gives
//! replaces `$value` in each [`Patch`] of its input, and the patches apply to the objects as
//! [JSON Patch][rfc6902]. An input without a value applies no patch, so the objects keep what
//! the file says, and the schema's `default` is that value.
//!
//! A patch of a chart release names no target: it changes the release's Helm values. Its input is
//! a value of them, at each of [`Input::values_paths`], which a form reads and writes in the
//! person's layer.
//!
//! [rfc6902]: https://www.rfc-editor.org/rfc/rfc6902
#![expect(
    clippy::disallowed_types,
    reason = "the objects, Helm values and a patch's values are JSON of any kind"
)]

use std::collections::BTreeMap;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::{Generate, Locales, SecretRef};
use crate::dns::is_dns_label;

/// A block of a form: the inputs whose `group` names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "InputGroup"))]
#[serde(rename_all = "camelCase")]
pub struct Group {
    /// Its name, camelCase, as an input's `group` gives it.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::INPUT)))]
    pub name: String,
    /// A short title for the block, in English.
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 40)))]
    pub label: String,
    /// What the inputs of the block set, in English.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub description: String,
    /// The label and description in other languages.
    #[cfg_attr(feature = "schema", schemars(extend("propertyNames" = {"type": "string", "pattern": crate::schema::pattern::LOCALE})))]
    pub locales: Locales<InputLocale>,
}

/// A value the person installing gives, or the installer generates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schema", schemars(extend("oneOf" = [
    {"required": ["secretRef"], "not": {"required": ["patches"]}},
    {"required": ["patches"], "not": {"required": ["secretRef"]}}
], "if" = {"required": ["generate"]}, "then" = {"not": {"anyOf": [{"required": ["group"]}, {"properties": {"required": {"const": true}}, "required": ["required"]}]}}, "else" = {"required": ["required", "label", "locales"]})))]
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
    /// The `name` of the form group that a form shows it in. Absent puts it in the first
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
    /// The destination Secret key. Templates inherit the deployment namespace.
    #[serde(default)]
    pub secret_ref: Option<SecretRef>,
    /// What a value is.
    pub schema: ValueSchema,
    /// What a value changes in the objects, or in the Helm values of a chart release.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<Patch>,
}

impl Input {
    /// Paths that hold the input in Helm values. Literal operations do not hold it.
    #[must_use]
    pub fn values_paths(&self) -> Option<Vec<Vec<String>>> {
        let mut paths = Vec::new();
        for patch in &self.patches {
            if patch.target.is_some() {
                return None;
            }
            for operation in &patch.patch {
                let (keys, value) = operation.assignment()?;
                if value == VALUE {
                    paths.push(keys);
                }
            }
        }
        (!paths.is_empty()).then_some(paths)
    }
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
    /// `string`, `integer`, `boolean` or `array`.
    #[serde(rename = "type")]
    pub kind: ValueType,
    /// What each item of an array is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<ItemSchema>,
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
    /// The value the objects or the Helm values hold when a person gives none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<InputValue>,
}

/// The JSON Schema of an item of an array.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ItemSchema {
    /// `string`, `integer` or `boolean`.
    #[serde(rename = "type")]
    pub kind: ItemType,
    /// What a string is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<ItemFormat>,
    /// A regular expression each string matches, in the syntax of [`ValueSchema::pattern`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub pattern: Option<String>,
}

/// The JSON type of an item of an array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ItemType {
    /// A JSON string.
    String,
    /// A JSON number without a fraction.
    Integer,
    /// `true` or `false`.
    Boolean,
}

/// What a string item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ItemFormat {
    /// The name of a namespace, an RFC 1123 label. Zeabur shows the list as a project picker.
    Namespace,
}

impl ItemSchema {
    /// Whether `item` is of this type and format, and matches the pattern.
    fn admits(&self, item: &Scalar) -> bool {
        match (self.kind, item) {
            (ItemType::String, Scalar::String(text)) => {
                let formatted = match self.format {
                    Some(ItemFormat::Namespace) => is_dns_label(text),
                    None => true,
                };
                formatted && self.pattern.as_ref().is_none_or(|p| matches(p, text))
            }
            (ItemType::Integer, Scalar::Integer(_)) | (ItemType::Boolean, Scalar::Boolean(_)) => {
                true
            }
            (ItemType::String | ItemType::Integer | ItemType::Boolean, _) => false,
        }
    }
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
    /// A JSON array of scalars.
    Array,
}

/// The value of an input.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(untagged)]
pub enum InputValue {
    /// One value.
    Scalar(Scalar),
    /// The items of an array.
    List(Vec<Scalar>),
}

impl InputValue {
    /// The JSON type of the value.
    #[must_use]
    pub const fn kind(&self) -> ValueType {
        match self {
            Self::Scalar(value) => value.kind(),
            Self::List(_) => ValueType::Array,
        }
    }

    /// An empty string: no value.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        matches!(self, Self::Scalar(value) if value.is_empty())
    }
}

impl From<Scalar> for InputValue {
    fn from(value: Scalar) -> Self {
        Self::Scalar(value)
    }
}

impl std::fmt::Display for InputValue {
    /// A scalar as its text, and a list as JSON, as [`ValueSchema::parse`] reads them.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Scalar(value) => value.fmt(f),
            Self::List(items) => {
                f.write_str(&serde_json::to_string(items).map_err(|_err| std::fmt::Error)?)
            }
        }
    }
}

/// A string, an integer or a boolean.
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

impl ValueSchema {
    /// Reads `text`, as a command line or a form gives it, as a value of this type. A list is a
    /// JSON array.
    ///
    /// # Errors
    ///
    /// The text is no value of the type.
    pub fn parse(&self, text: &str) -> Result<InputValue, ValueProblem> {
        match self.kind {
            ValueType::String => Some(Scalar::String(text.to_owned()).into()),
            ValueType::Integer => text.parse().ok().map(|i| Scalar::Integer(i).into()),
            ValueType::Boolean => text.parse().ok().map(|b| Scalar::Boolean(b).into()),
            ValueType::Array => serde_json::from_str(text).ok().map(InputValue::List),
        }
        .ok_or(ValueProblem::Type(self.kind))
    }

    /// Why `value` does not fit the schema. A pattern that does not compile does not match.
    #[must_use]
    pub fn problem(&self, value: &InputValue) -> Option<ValueProblem> {
        if value.kind() != self.kind {
            return Some(ValueProblem::Type(self.kind));
        }
        match value {
            InputValue::Scalar(scalar) => self.scalar_problem(scalar),
            InputValue::List(items) => {
                let fits = |item| self.items.as_ref().is_none_or(|schema| schema.admits(item));
                (!items.iter().all(fits)).then_some(ValueProblem::Item)
            }
        }
    }

    fn scalar_problem(&self, value: &Scalar) -> Option<ValueProblem> {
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
                    && !matches(pattern, s)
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

/// Whether `text` matches `pattern`. A pattern that does not compile matches nothing.
fn matches(pattern: &str, text: &str) -> bool {
    regex::Regex::new(pattern).is_ok_and(|r| r.is_match(text))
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
    /// An item is of another type or format than `items`, or does not match its pattern.
    #[error("an item is not what the items of the list are")]
    Item,
}

#[expect(clippy::struct_field_names, reason = "the file's key is `patch`")]
/// JSON Patch operations on one object, or on the Helm values of a chart release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    /// The release to patch. Only components specify a release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
    /// The object, as the file writes it. Absent in an input of a chart release, whose patch
    /// changes the release's Helm values.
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

impl Operation {
    /// The keys holding the input itself, excluding literal operations.
    #[must_use]
    pub fn values_path(&self) -> Option<Vec<String>> {
        let (keys, value) = self.assignment()?;
        (value == VALUE).then_some(keys)
    }

    /// The decoded Helm pointer and the value to write.
    pub(crate) fn assignment(&self) -> Option<(Vec<String>, &serde_json::Value)> {
        let (Self::Add { path, value } | Self::Replace { path, value }) = self else {
            return None;
        };
        let keys = path
            .strip_prefix('/')?
            .split('/')
            .map(|key| key.replace("~1", "/").replace("~0", "~"))
            .collect();
        Some((keys, value))
    }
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
    /// A patch has no target.
    #[error("A patch of the input {0} has no target.")]
    NoTarget(String),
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
            | Self::NoTarget(input)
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
            Self::NoTarget(_) | Self::Target { .. } | Self::Patch { .. }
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
    /// The identity of an object within a namespace, independent of the API version.
    #[must_use]
    pub fn from_object(object: &serde_json::Value) -> Option<Self> {
        let head = Head::deserialize(object).ok()?;
        Some(Self {
            group: head
                .api_version
                .rsplit_once('/')
                .map(|(group, _)| group.to_owned()),
            kind: head.kind,
            name: head.metadata.name,
        })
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
    values: &BTreeMap<String, InputValue>,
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
                return Err(ApplyError::NoTarget(input.name.clone()));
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
            work.push((input, at, patch, found, value));
        }
    }
    for (input, at, patch, found, value) in work {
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

/// Applies `operations` as they are written to a copy of `document`.
///
/// # Errors
///
/// An operation does not apply, in the words of JSON Patch.
pub fn try_patch(document: &serde_json::Value, operations: &[Operation]) -> Result<(), String> {
    let patch: json_patch::Patch = serde_json::to_value(operations)
        .and_then(serde_json::from_value)
        .map_err(|e| e.to_string())?;
    json_patch::patch(&mut document.clone(), &patch).map_err(|e| e.to_string())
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
        .filter(|(_, o)| Target::from_object(o).as_ref() == Some(target))
        .map(|(i, _)| i);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// `operations` with each `value` of [`VALUE`] set to `value`, and [`VALUE`] inside a longer
/// string `value` set to its text.
fn with_value(
    operations: &[Operation],
    value: &InputValue,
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn input(patches: &serde_json::Value) -> Input {
        serde_json::from_value(json!({
            "name": "n", "description": "n", "schema": {"type": "string"}, "patches": patches,
        }))
        .unwrap()
    }

    #[test]
    fn the_values_paths_are_the_unescaped_pointers_of_the_operations() {
        let path = "/podAnnotations/example.com~1a~0b/0";
        let set = json!({"op": "add", "path": path, "value": "$value"});
        assert_eq!(
            input(&json!([{"patch": [set, {"op": "replace", "path": "/b", "value": "$value"}]}]))
                .values_paths(),
            Some(vec![
                ["podAnnotations", "example.com/a~b", "0"]
                    .map(str::to_owned)
                    .to_vec(),
                vec!["b".to_owned()],
            ])
        );
        let target = json!({"kind": "ConfigMap", "name": "app"});
        for patches in [
            json!([]),
            json!([{"patch": []}]),
            json!([{"patch": [set, {"op": "remove", "path": "/a"}]}]),
            json!([{"target": target, "patch": [set]}]),
            json!([{"patch": [{"op": "add", "path": "/a", "value": "x-$value"}]}]),
            json!([{"patch": [{"op": "remove", "path": "/a"}]}]),
            json!([{"patch": [{"op": "replace", "path": "", "value": "$value"}]}]),
        ] {
            assert_eq!(input(&patches).values_paths(), None, "{patches}");
        }
    }

    #[test]
    fn each_item_of_a_list_matches_the_pattern_of_its_items() {
        let schema: ValueSchema = serde_json::from_value(
            json!({"type": "array", "items": {"type": "string", "pattern": "^[a-z]+$"}}),
        )
        .unwrap();
        let problem = |items: &[&str]| {
            let items = items.iter().map(|i| Scalar::String((*i).to_owned()));
            schema.problem(&InputValue::List(items.collect()))
        };
        assert_eq!(problem(&[]), None);
        assert_eq!(problem(&["a", "b"]), None);
        assert_eq!(problem(&["a", "1"]), Some(ValueProblem::Item));
    }

    #[test]
    fn the_text_of_a_value_reads_back_as_the_value() {
        for (schema, value) in [
            (json!({"type": "boolean"}), json!(false)),
            (json!({"type": "integer"}), json!(3)),
            (json!({"type": "string"}), json!("3")),
            (
                json!({"type": "array", "items": {"type": "string"}}),
                json!(["a", "b"]),
            ),
        ] {
            let schema: ValueSchema = serde_json::from_value(schema).unwrap();
            let value: InputValue = serde_json::from_value(value).unwrap();
            assert_eq!(schema.parse(&value.to_string()), Ok(value.clone()));
            assert_eq!(schema.problem(&value), None);
        }
    }
}
