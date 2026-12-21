//! The objects of a template for one namespace.
//!
//! Rendering follows [the catalog's rules for clients][template-clients]. `manifests.yaml` is
//! plain Kubernetes YAML without namespaces. Rendering puts every object in the namespace, then
//! applies the patches of the [inputs](zeabur_catalog_format::input) that have a value.
//!
//! [template-clients]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/template-clients.mdx

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::ByteString;
use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use regex_syntax::ast::{
    self, AssertionKind, Ast, ClassSet, ClassSetItem, GroupKind, Literal, LiteralKind,
    RepetitionKind, RepetitionRange, Span,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use zeabur_catalog_format::app::{App, CLUSTER_SCOPED, Release as AppRelease, Scope};
use zeabur_catalog_format::common::Generate;
use zeabur_catalog_format::input::{
    self, ApplyError, Input, Operation, Scalar, VALUE, ValueProblem, ValueSchema, ValueType,
};
use zeabur_catalog_format::template::{Group, Published};
use zeabur_catalog_format::{Template, TemplateDir};

use crate::dns::is_dns_label;
use crate::services::{self, Derived};

/// The label that names the instance of a template; `kubectl delete -l` finds every object.
pub const INSTANCE_LABEL: &str = "app.kubernetes.io/instance";
/// The label that names the template.
pub const TEMPLATE_LABEL: &str = "templates.zeabur.com/template";
/// The label that names the template's version.
pub const VERSION_LABEL: &str = "app.kubernetes.io/version";

/// What a deploy gives a template.
#[derive(Debug, Clone, Copy)]
pub struct Options<'a> {
    /// The namespace the objects go in.
    pub namespace: &'a str,
    /// The values of the inputs that are not generated.
    pub inputs: &'a BTreeMap<String, Scalar>,
}

/// Why a template does not render.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    /// The namespace is not a DNS label.
    #[error("The namespace {0} is not a DNS label.")]
    Namespace(String),
    /// A generated input was given.
    #[error("The input {0} is generated into a Secret; do not give it.")]
    Generated(String),
    /// A required input is missing.
    #[error("The input {0} is required.")]
    Missing(String),
    /// A value does not fit its input's schema.
    #[error("The value of {input} is wrong: {problem}.")]
    Value {
        /// The input.
        input: String,
        /// What is wrong.
        problem: ValueProblem,
    },
    /// The template has no such input.
    #[error("The template has no input {0}.")]
    UnknownInput(String),
    /// The template does not read, or its patches do not apply.
    #[error("The template {template} does not read: {detail}")]
    Broken {
        /// The template.
        template: String,
        /// What is wrong.
        detail: String,
    },
}

impl RenderError {
    /// The code that `conformance/template/` gives this error.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Namespace(_) => "invalid-namespace",
            Self::Generated(_) => "generated-input",
            Self::Missing(_) => "missing-input",
            Self::Value { .. } => "invalid-value",
            Self::UnknownInput(_) => "unknown-input",
            Self::Broken { .. } => "broken",
        }
    }

    /// The input this error names.
    #[must_use]
    pub fn input(&self) -> Option<&str> {
        match self {
            Self::Generated(input)
            | Self::Missing(input)
            | Self::Value { input, .. }
            | Self::UnknownInput(input) => Some(input),
            Self::Namespace(_) | Self::Broken { .. } => None,
        }
    }

    /// The template is wrong, not the options.
    #[must_use]
    pub const fn is_internal(&self) -> bool {
        matches!(self, Self::Broken { .. })
    }

    fn from_apply(id: &str, error: ApplyError) -> Self {
        match error {
            ApplyError::Missing(input) => Self::Missing(input),
            ApplyError::Generated(input) => Self::Generated(input),
            ApplyError::Unknown(input) => Self::UnknownInput(input),
            ApplyError::Value { input, problem } => Self::Value { input, problem },
            e @ (ApplyError::Untargeted(_)
            | ApplyError::Target { .. }
            | ApplyError::Patch { .. }) => Self::Broken {
                template: id.to_owned(),
                detail: e.to_string(),
            },
        }
    }
}

/// The input whose value names the instance, so that a namespace holds more than one.
pub const NAME_INPUT: &str = "name";

/// The labels every object of the template `id` gets with the values `inputs`. The instance is
/// the value of the input [`NAME_INPUT`] when it is given, and `id` otherwise.
#[must_use]
pub fn labels(
    id: &str,
    template: &Template,
    inputs: &BTreeMap<String, Scalar>,
) -> BTreeMap<String, String> {
    let instance = inputs
        .get(NAME_INPUT)
        .filter(|v| !v.is_empty() && template.inputs.iter().any(|i| i.name == NAME_INPUT))
        .map_or_else(|| id.to_owned(), ToString::to_string);
    [
        (INSTANCE_LABEL, instance.as_str()),
        (TEMPLATE_LABEL, id),
        (VERSION_LABEL, template.metadata.version.as_str()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect()
}

/// The `metadata.namespace` of an object.
#[derive(Debug, Deserialize)]
struct Namespaced {
    #[serde(default)]
    metadata: NamespacedMetadata,
}

#[derive(Debug, Default, Deserialize)]
struct NamespacedMetadata {
    #[serde(default)]
    namespace: Option<String>,
}

/// The objects of `manifests.yaml`, in its order.
///
/// # Errors
///
/// The text is no YAML.
#[expect(
    clippy::disallowed_types,
    reason = "a template holds Kubernetes objects of any kind, custom resources included"
)]
pub fn objects(manifests: &str) -> Result<Vec<Value>, String> {
    let documents: Vec<Value> =
        serde_saphyr::from_multiple(manifests).map_err(|e| e.to_string())?;
    Ok(documents.into_iter().filter(|o| !o.is_null()).collect())
}

/// Checks what rendering needs of the template `id` itself: `template.yaml` and the text of its
/// `manifests.yaml`.
///
/// The objects have no namespace. Each input has a unique name and Secret key, and a schema
/// whose pattern every client reads the same way and whose default and choices fit it. A
/// generated input makes random strings into a Secret and patches nothing. Every other input
/// patches: each target names one object, and the default is what the object holds at each path
/// the input replaces.
///
/// # Errors
///
/// [`RenderError::Broken`] with what is wrong.
pub fn check(id: &str, template: &Template, manifests: &str) -> Result<(), RenderError> {
    let broken = |detail: String| RenderError::Broken {
        template: id.to_owned(),
        detail,
    };
    let objects = objects(manifests).map_err(broken)?;
    for object in &objects {
        if Namespaced::deserialize(object).is_ok_and(|o| o.metadata.namespace.is_some()) {
            return Err(broken(
                "an object has a namespace; the installer sets it".to_owned(),
            ));
        }
    }
    scalar_inputs(&template.inputs).map_err(broken)?;
    check_inputs(
        &template.inputs,
        &BTreeMap::from([("", Held::Objects(objects))]),
    )
    .map_err(broken)?;
    check_groups(&template.groups, &template.inputs).map_err(broken)?;
    let mut secrets = BTreeSet::new();
    for input in &template.inputs {
        if input
            .secret_ref
            .as_ref()
            .is_some_and(|s| s.namespace.is_some())
        {
            return Err(broken(format!(
                "input {}: a template's Secret is in its project, so its secretRef names no \
                 namespace",
                input.name
            )));
        }
        if let Some(secret) = &input.secret_ref
            && !secrets.insert((secret.name.as_str(), secret.key.as_str()))
        {
            return Err(broken(format!(
                "duplicate Secret key {}/{}",
                secret.name, secret.key
            )));
        }
        match (&input.generate, &input.secret_ref) {
            (None, None) => {}
            (Some(Generate::Random { .. }), Some(_))
                if input.patches.is_empty() && input.schema.kind == ValueType::String => {}
            _ => {
                return Err(broken(format!(
                    "input {}: a generated input makes a random string into a Secret and patches nothing",
                    input.name
                )));
            }
        }
    }
    Ok(())
}

/// Checks what installing the app needs of `app.yaml` and the files of its inline releases, by
/// name in `files`, beyond the rules of its scope.
///
/// Release names are unique and a manifest release has one digest per URL. Each inline file is
/// YAML of objects, and a project app's objects name no namespace and are of no cluster-scoped
/// kind. The inputs pass [`check_inputs`] against the values of each Helm release and the
/// objects of each inline release, and [`check_groups`]. A Secret key belongs to one input. A
/// random input fills a Secret and patches nothing; a clusterIP input patches and has no
/// Secret.
///
/// # Errors
///
/// What is wrong.
pub fn check_app(app: &App, files: &BTreeMap<String, String>) -> Result<(), String> {
    let mut releases = BTreeMap::new();
    for release in &app.releases {
        let Some(name) = release.name() else { continue };
        let held = match release {
            AppRelease::Helm(helm) => Some(Held::Values(Value::Object(helm.values.clone()))),
            AppRelease::Inline(inline) => {
                let text = files
                    .get(&inline.file)
                    .ok_or_else(|| format!("release {name}: no file {}", inline.file))?;
                let objects = objects(text).map_err(|e| format!("{}: {e}", inline.file))?;
                if app.scope == Scope::Project {
                    project_objects(&objects).map_err(|e| format!("{}: {e}", inline.file))?;
                }
                Some(Held::Objects(objects))
            }
            AppRelease::Manifest(manifest) => {
                if manifest.urls.len() != manifest.url_digests.len() {
                    return Err(format!("release {name}: one digest per URL, in order"));
                }
                Some(Held::Fetched)
            }
            AppRelease::Unknown => None,
        };
        if releases.contains_key(name) {
            return Err(format!("duplicate release {name}"));
        }
        releases.insert(name, held);
    }
    let held: BTreeMap<&str, Held> = releases
        .into_iter()
        .filter_map(|(name, held)| Some((name, held?)))
        .collect();
    check_inputs(&app.inputs, &held)?;
    check_groups(&app.groups, &app.inputs)?;
    let mut secrets = BTreeSet::new();
    for input in &app.inputs {
        if let Some(secret) = &input.secret_ref
            && !secrets.insert((secret.namespace.as_deref(), &secret.name, &secret.key))
        {
            return Err(format!(
                "duplicate Secret key {}/{}",
                secret.name, secret.key
            ));
        }
        let fits = match input.generate {
            None => true,
            Some(Generate::Random { .. }) => {
                input.secret_ref.is_some()
                    && input.patches.is_empty()
                    && input.schema.kind == ValueType::String
            }
            Some(Generate::ClusterIp) => input.secret_ref.is_none() && !input.patches.is_empty(),
            Some(Generate::Unknown) => false,
        };
        if !fits || (input.generate.is_some() && input.required) {
            return Err(format!(
                "input {}: a random input fills a Secret and patches nothing, a clusterIP input \
                 patches and has no Secret, and neither is required",
                input.name
            ));
        }
    }
    Ok(())
}

/// Checks that the objects of a project app name no namespace and are of no cluster-scoped kind.
#[expect(clippy::disallowed_types, reason = "the objects are of any kind")]
fn project_objects(objects: &[Value]) -> Result<(), String> {
    for object in objects {
        let Ok(head) = Head::deserialize(object) else {
            continue;
        };
        if head.metadata.namespace.is_some() {
            return Err(format!(
                "the object {} has a namespace; the installer sets it",
                head.metadata.name
            ));
        }
        if CLUSTER_SCOPED.contains(&head.kind.as_str()) {
            return Err(format!(
                "the {} {} is cluster-scoped; a project app holds only namespaced objects",
                head.kind, head.metadata.name
            ));
        }
    }
    Ok(())
}

/// The `kind`, `metadata.name` and `metadata.namespace` of an object.
#[derive(Debug, Deserialize)]
struct Head {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    metadata: HeadMetadata,
}

#[derive(Debug, Default, Deserialize)]
struct HeadMetadata {
    #[serde(default)]
    name: String,
    #[serde(default)]
    namespace: Option<String>,
}

/// Checks the form groups of a template, or `&[]` for an inline release: names are unique, each
/// input's `group` names one of `groups`, a generated input names none, and each group has an
/// input.
///
/// # Errors
///
/// What is wrong.
pub fn check_groups(groups: &[Group], inputs: &[Input]) -> Result<(), String> {
    let mut names = BTreeSet::new();
    for group in groups {
        if !names.insert(group.name.as_str()) {
            return Err(format!("duplicate group {}", group.name));
        }
    }
    let mut used = BTreeSet::new();
    for input in inputs {
        let Some(group) = &input.group else { continue };
        if input.generate.is_some() {
            return Err(format!(
                "input {}: a generated input takes no group",
                input.name
            ));
        }
        if !names.contains(group.as_str()) {
            return Err(format!(
                "input {} names the group {group}, which groups does not list",
                input.name
            ));
        }
        used.insert(group.as_str());
    }
    if let Some(unused) = names.difference(&used).next() {
        return Err(format!("the group {unused} has no input"));
    }
    Ok(())
}

/// Checks that no input is a list: a v3 installer answers with scalars only.
///
/// # Errors
///
/// The first list input.
pub fn scalar_inputs(inputs: &[Input]) -> Result<(), String> {
    inputs
        .iter()
        .find(|i| i.schema.kind == ValueType::Array)
        .map_or(Ok(()), |input| {
            Err(format!(
                "input {} is a list, which only an app takes",
                input.name
            ))
        })
}

/// What a release holds for the patches of inputs to change.
#[expect(
    clippy::disallowed_types,
    reason = "Helm values and objects are of any shape, custom resources included"
)]
#[derive(Debug, Clone)]
pub enum Held {
    /// The values of a Helm release, which a patch without a target changes.
    Values(Value),
    /// The objects of a file, which a patch with a target changes.
    Objects(Vec<Value>),
    /// The objects at the URLs of a manifest release, which a patch with a target changes. They
    /// are fetched at install, so the patch is checked there.
    Fetched,
}

/// Checks the inputs of a template, an inline release or an app against what each release holds.
///
/// `releases` are by name. A patch names its release, or there is one. The rules are what
/// [`check`] says of inputs that are not generated.
///
/// # Errors
///
/// What is wrong.
#[expect(
    clippy::disallowed_methods,
    reason = "the objects are of any kind, custom resources included"
)]
pub fn check_inputs(inputs: &[Input], releases: &BTreeMap<&str, Held>) -> Result<(), String> {
    let only = (releases.len() == 1)
        .then(|| releases.values().next())
        .flatten();
    let secrets = input::generated_secrets(inputs);
    let mut names = BTreeSet::new();
    for input in inputs {
        let name = &input.name;
        if !names.insert(name.as_str()) {
            return Err(format!("duplicate input {name}"));
        }
        check_schema(&input.schema).map_err(|e| format!("input {name}: {e}"))?;
        if matches!(input.generate, Some(Generate::Random { .. })) {
            continue;
        }
        if input.patches.is_empty() && input.secret_ref.is_none() {
            return Err(format!("input {name} patches nothing"));
        }
        for patch in &input.patches {
            let held = patch
                .release
                .as_ref()
                .map_or(only, |release| releases.get(release.as_str()))
                .ok_or_else(|| format!("input {name}: a patch names no release it can change"))?;
            let (object, secret) = match (held, &patch.target) {
                (Held::Fetched, Some(_)) => (None, false),
                (Held::Values(values), None) => (Some(values), false),
                (Held::Objects(objects), Some(target)) => {
                    let found = match (
                        input::target(objects, target),
                        input::target(&secrets, target),
                    ) {
                        (Some(index), None) => objects.get(index).map(|o| (Some(o), false)),
                        (None, Some(index)) => secrets.get(index).map(|o| (Some(o), true)),
                        _ => None,
                    };
                    found.ok_or_else(|| {
                        format!("input {name} patches {target}, which the objects do not hold once")
                    })?
                }
                (Held::Values(_), Some(target)) => {
                    return Err(format!(
                        "input {name} patches {target} of a Helm release, whose values a patch \
                         without a target changes"
                    ));
                }
                (Held::Objects(_) | Held::Fetched, None) => {
                    return Err(format!(
                        "input {name} patches the values of a Helm release, and its release is none"
                    ));
                }
            };
            let target = patch
                .target
                .as_ref()
                .map_or_else(|| "the values".to_owned(), ToString::to_string);
            for operation in &patch.patch {
                if secret
                    && !matches!(operation, Operation::Replace { path, .. } if path == "/metadata/name")
                {
                    return Err(format!(
                        "input {name}: a patch of the Secret of a generated input only replaces /metadata/name"
                    ));
                }
                match operation {
                    Operation::Replace { path, value }
                        if value.as_str().is_some_and(|v| v.contains(VALUE)) =>
                    {
                        let Some(object) = object else { continue };
                        let held = object.pointer(path).ok_or_else(|| {
                            format!(
                                "input {name} replaces {path} of {target}, which it does not hold"
                            )
                        })?;
                        if let Some(default) = &input.schema.default
                            && held != &input::with_default(value, default)
                        {
                            return Err(format!(
                                "input {name}: its default is not what {target} holds at {path}"
                            ));
                        }
                    }
                    Operation::Add { value, .. }
                    | Operation::Replace { value, .. }
                    | Operation::Test { value, .. } => {
                        if !value.is_string() && contains_value(value) {
                            return Err(format!(
                                "input {name}: {VALUE} stands for a whole value or is inside a string value"
                            ));
                        }
                    }
                    Operation::Remove { .. } | Operation::Move { .. } | Operation::Copy { .. } => {}
                }
            }
        }
    }
    Ok(())
}

/// Whether `$value` is inside `value`.
#[expect(clippy::disallowed_types, reason = "an operation's value is any JSON")]
fn contains_value(value: &Value) -> bool {
    match value {
        Value::String(s) => s.contains(VALUE),
        Value::Array(items) => items.iter().any(contains_value),
        Value::Object(members) => members.values().any(contains_value),
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}

/// Checks that the pattern of `schema` is read the same way by every client and fits it.
///
/// The pattern matches whole values, and the default and choices fit the schema. Only an
/// `array` has `items`, of a scalar type, and `format` is on strings.
fn check_schema(schema: &ValueSchema) -> Result<(), String> {
    let items = schema.items.as_deref();
    if (schema.kind == ValueType::Array)
        != items.is_some_and(|i| i.kind != ValueType::Array && i.items.is_none())
    {
        return Err("an array has items, of a string, integer or boolean".to_owned());
    }
    if let Some(items) = items {
        check_schema(items).map_err(|e| format!("its items: {e}"))?;
    }
    if schema.format.is_some() && schema.kind != ValueType::String {
        return Err("a format is for strings".to_owned());
    }
    if let Some(pattern) = &schema.pattern {
        if schema.kind != ValueType::String {
            return Err("a pattern is for strings".to_owned());
        }
        if let Some(problem) = pattern_problem(pattern) {
            return Err(format!("the pattern: {problem}"));
        }
        if !pattern.starts_with('^') || !pattern.ends_with('$') {
            return Err("the pattern does not start with ^ and end with $".to_owned());
        }
    }
    for value in schema.choices.iter().flatten() {
        if let Some(problem) = schema.problem(value) {
            return Err(format!("{value}: {problem}"));
        }
    }
    if let Some(default) = &schema.default
        && let Some(problem) = schema.answer_problem(default)
    {
        return Err(format!("{default}: {problem}"));
    }
    Ok(())
}

/// The objects of the template `id` for `options`, in the order of `manifests.yaml`, each in the
/// namespace and with the template's [`labels`].
///
/// `template` is the template as `templates/<id>.json` publishes it, and `manifests` the text of
/// its `manifests.yaml`.
///
/// # Errors
///
/// The options do not fit the template, or the template is [broken](RenderError::Broken).
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a template renders Kubernetes objects of any kind, custom resources included"
)]
pub fn render(
    id: &str,
    template: &Published,
    manifests: &str,
    options: &Options<'_>,
) -> Result<Vec<Value>, RenderError> {
    let broken = |detail: String| RenderError::Broken {
        template: id.to_owned(),
        detail,
    };
    check(id, &template.template, manifests)?;
    if !is_dns_label(options.namespace) {
        return Err(RenderError::Namespace(options.namespace.to_owned()));
    }
    let mut objects = objects(manifests).map_err(broken)?;
    input::apply(&mut objects, &template.template.inputs, options.inputs)
        .map_err(|e| RenderError::from_apply(id, e))?;
    let labels = labels(id, &template.template, options.inputs);
    for object in &mut objects {
        let Some(metadata) = object
            .as_object_mut()
            .map(|o| child(o, "metadata"))
            .and_then(Value::as_object_mut)
        else {
            return Err(broken("an object that is not a mapping".to_owned()));
        };
        metadata.insert("namespace".to_owned(), Value::from(options.namespace));
        let Some(object_labels) = child(metadata, "labels").as_object_mut() else {
            return Err(broken(
                "an object whose labels are not a mapping".to_owned(),
            ));
        };
        for (k, v) in &labels {
            object_labels.insert(k.clone(), Value::from(v.as_str()));
        }
    }
    Ok(objects)
}

/// Makes the Secrets for generated template inputs, with the names they have once the values of
/// `options` apply. The manifest render never holds these values.
///
/// # Errors
///
/// The options do not fit the template, an input has no Secret reference, its generator or
/// schema fails, or `fill` fails.
pub fn generated_secrets(
    id: &str,
    published: &Published,
    manifests: &str,
    options: &Options<'_>,
    fill: &mut impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<Vec<Secret>, RenderError> {
    let mut objects = objects(manifests).map_err(|detail| RenderError::Broken {
        template: id.to_owned(),
        detail,
    })?;
    let names = input::apply(&mut objects, &published.template.inputs, options.inputs)
        .map_err(|e| RenderError::from_apply(id, e))?;
    let mut grouped = BTreeMap::<_, BTreeMap<_, _>>::new();
    for input in &published.template.inputs {
        let Some(generate) = input.generate else {
            continue;
        };
        let broken = |detail: String| RenderError::Broken {
            template: id.to_owned(),
            detail: format!("input {}: {detail}", input.name),
        };
        let Generate::Random { bytes, encoding } = generate else {
            return Err(broken("a template generates random values only".to_owned()));
        };
        let secret = input
            .secret_ref
            .as_ref()
            .ok_or_else(|| broken("no Secret reference".to_owned()))?;
        let value = crate::inputs::random(bytes, encoding, &mut *fill).map_err(broken)?;
        if let Some(problem) = input.schema.problem(&Scalar::String(value.clone())) {
            return Err(RenderError::Value {
                input: input.name.clone(),
                problem,
            });
        }
        let name = names.get(&secret.name).unwrap_or(&secret.name);
        grouped
            .entry(name.clone())
            .or_default()
            .insert(secret.key.clone(), ByteString(value.into_bytes()));
    }
    let labels = labels(id, &published.template, options.inputs);
    Ok(grouped
        .into_iter()
        .map(|(name, data)| Secret {
            metadata: ObjectMeta {
                name: Some(name),
                namespace: Some(options.namespace.to_owned()),
                labels: Some(labels.clone()),
                ..ObjectMeta::default()
            },
            data: Some(data),
            type_: Some("Opaque".to_owned()),
            ..Secret::default()
        })
        .collect())
}

/// The services that the manifests of the template `id` give, as `templates/<id>.json` publishes
/// them.
///
/// # Errors
///
/// The template is [broken](RenderError::Broken).
pub fn services(id: &str, dir: &TemplateDir) -> Result<Derived, RenderError> {
    let objects = objects(&dir.manifests).map_err(|detail| RenderError::Broken {
        template: id.to_owned(),
        detail,
    })?;
    Ok(services::derive(&objects))
}

/// The template `id` as `templates/<id>.json` publishes it: `template.yaml` with the
/// [`services()`] of its manifests. The template lint reports what the services leave out.
///
/// # Errors
///
/// The template is [broken](RenderError::Broken).
pub fn publish(id: &str, dir: &TemplateDir) -> Result<Published, RenderError> {
    Ok(Published {
        template: dir.template.clone(),
        services: services(id, dir)?.services,
    })
}

/// The value of `key`, an empty object when `object` lacks it.
#[expect(
    clippy::disallowed_types,
    reason = "a part of a rendered object, which may be of any kind"
)]
fn child<'a>(object: &'a mut Map<String, Value>, key: &str) -> &'a mut Value {
    object
        .entry(key)
        .or_insert_with(|| Value::Object(Map::new()))
}

/// Why `pattern` is outside [the syntax every client reads the same way][template-clients]:
/// ASCII literals, bracket classes of literals and ranges, groups, `|`, repetition up to
/// [`MAX_REPEAT`], `^` and `$`. RE2, the `regex` crate and JavaScript differ on the rest, such as
/// `.`, which ends at different line terminators, `\d`, `\s`, `\b`, `\p{..}`, flags and nested
/// classes.
///
/// [template-clients]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/template-clients.mdx
/// The largest count RE2 repeats, as in `a{1000}`.
const MAX_REPEAT: u32 = 1000;

fn pattern_problem(pattern: &str) -> Option<String> {
    if !pattern.is_ascii() {
        return Some("it has a character that is not ASCII".to_owned());
    }
    let ast = match ast::parse::Parser::new().parse(pattern) {
        Ok(ast) => ast,
        Err(e) => return Some(e.to_string()),
    };
    let span = portable(&ast).err()?;
    let text = pattern
        .get(span.start.offset..span.end.offset)
        .unwrap_or(pattern);
    Some(format!("{text} is not read the same way by every client"))
}

fn portable(ast: &Ast) -> Result<(), Span> {
    match ast {
        Ast::Empty(_) => Ok(()),
        Ast::Dot(span) => Err(**span),
        Ast::Literal(literal) => portable_literal(literal),
        Ast::Assertion(assertion) => match assertion.kind {
            AssertionKind::StartLine | AssertionKind::EndLine => Ok(()),
            AssertionKind::StartText
            | AssertionKind::EndText
            | AssertionKind::WordBoundary
            | AssertionKind::NotWordBoundary
            | AssertionKind::WordBoundaryStart
            | AssertionKind::WordBoundaryEnd
            | AssertionKind::WordBoundaryStartAngle
            | AssertionKind::WordBoundaryEndAngle
            | AssertionKind::WordBoundaryStartHalf
            | AssertionKind::WordBoundaryEndHalf => Err(assertion.span),
        },
        // A negated class matches a character outside ASCII, which JavaScript counts in UTF-16
        // units.
        Ast::ClassBracketed(class) if class.negated => Err(class.span),
        Ast::ClassBracketed(class) => match &class.kind {
            ClassSet::Item(item) => portable_item(item),
            ClassSet::BinaryOp(op) => Err(op.span),
        },
        Ast::Repetition(repetition) => match repetition.op.kind {
            RepetitionKind::Range(
                RepetitionRange::Exactly(n)
                | RepetitionRange::AtLeast(n)
                | RepetitionRange::Bounded(_, n),
            ) if n > MAX_REPEAT => Err(repetition.op.span),
            _ if matches!(*repetition.ast, Ast::Repetition(_)) => Err(repetition.op.span),
            RepetitionKind::ZeroOrOne
            | RepetitionKind::ZeroOrMore
            | RepetitionKind::OneOrMore
            | RepetitionKind::Range(_) => portable(&repetition.ast),
        },
        Ast::Group(group) => match &group.kind {
            GroupKind::CaptureIndex(_) => portable(&group.ast),
            GroupKind::NonCapturing(flags) if flags.items.is_empty() => portable(&group.ast),
            GroupKind::NonCapturing(_) | GroupKind::CaptureName { .. } => Err(group.span),
        },
        Ast::Alternation(alternation) => alternation.asts.iter().try_for_each(portable),
        Ast::Concat(concat) => concat.asts.iter().try_for_each(portable),
        Ast::Flags(flags) => Err(flags.span),
        Ast::ClassUnicode(class) => Err(class.span),
        Ast::ClassPerl(class) => Err(class.span),
    }
}

/// A member of a bracket class. A `]` is escaped: JavaScript reads `[]` as an empty class.
fn portable_item(item: &ClassSetItem) -> Result<(), Span> {
    match item {
        ClassSetItem::Literal(literal)
            if literal.kind == LiteralKind::Verbatim && literal.c == ']' =>
        {
            Err(literal.span)
        }
        ClassSetItem::Literal(literal) => portable_literal(literal),
        ClassSetItem::Range(range) => {
            portable_literal(&range.start)?;
            portable_literal(&range.end)
        }
        ClassSetItem::Union(union) => union.items.iter().try_for_each(portable_item),
        ClassSetItem::Empty(span) => Err(*span),
        ClassSetItem::Ascii(class) => Err(class.span),
        ClassSetItem::Unicode(class) => Err(class.span),
        ClassSetItem::Perl(class) => Err(class.span),
        ClassSetItem::Bracketed(class) => Err(class.span),
    }
}

/// A character as itself, or a special character escaped.
const fn portable_literal(literal: &Literal) -> Result<(), Span> {
    match literal.kind {
        LiteralKind::Verbatim | LiteralKind::Meta | LiteralKind::Superfluous => Ok(()),
        LiteralKind::Octal
        | LiteralKind::HexFixed(_)
        | LiteralKind::HexBrace(_)
        | LiteralKind::Special(_) => Err(literal.span),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_keeps_to_what_every_client_reads_the_same_way() {
        for pattern in [
            "^[A-Za-z0-9_-]{43}$",
            r"^[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}$",
            "^[a-z0-9]([-a-z0-9]*[a-z0-9])?$",
            "^(?:465|587)$",
            r"^https://[A-Za-z0-9.-]+(:443)?(/[A-Za-z0-9._~/-]*)?$",
            "[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+",
            r"[\]a]+",
            "a|",
            "x{2,}?",
            "a{1000}",
            "a{0,1000}",
        ] {
            assert_eq!(pattern_problem(pattern), None, "{pattern}");
        }
        for (pattern, at) in [
            (r"\d+", r"\d"),
            (r"[^@\s]+", "[^@\\s]"),
            ("[^@ ]+", "[^@ ]"),
            ("a++", "+"),
            ("a{2}*", "*"),
            (r"\w", r"\w"),
            (r"x\b", r"\b"),
            (r"\p{Greek}", r"\p{Greek}"),
            ("(?i)https", "(?i)"),
            ("(?i:a)", "(?i:a)"),
            ("(?P<n>a)", "(?P<n>a)"),
            (r"\Aa\z", r"\A"),
            (r"\x61", r"\x61"),
            (r"\t", r"\t"),
            ("[[:digit:]]", "[:digit:]"),
            ("[a[b]]", "[b]"),
            ("[a&&b]", "a&&b"),
            ("[]a]", "]"),
            (".+", "."),
            ("a{1001}", "{1001}"),
            ("a{2,1001}", "{2,1001}"),
            ("a{1001,}", "{1001,}"),
            ("caf\u{e9}", "it has a character that is not ASCII"),
        ] {
            let problem = pattern_problem(pattern).unwrap_or_default();
            assert!(problem.starts_with(at), "{pattern}: {problem}");
        }
        for unread in ["a{", "a{,3}", r"\141", r"\1"] {
            assert!(pattern_problem(unread).is_some(), "{unread}");
        }
    }
}
