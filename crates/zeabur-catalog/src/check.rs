//! `zeabur-catalog check`: the problems of a catalog checkout that CI finds without a cluster.
//!
//! Each component and template file must pass its schema in `schema/v2/`. The components must
//! then fit together: references, install order, contributions, settings, Secrets and what they
//! provision, with the test data of each component's `e2e.yaml`.
//! Each template must render, and fit the repository: its ID, services, version and requires. Then
//! the repository's policy: licences, languages, READMEs and Kubernetes versions.
#![expect(
    clippy::disallowed_types,
    reason = "a file is checked against its JSON Schema as JSON of any shape"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use jsonschema::paths::LocationSegment;
use regex::Regex;
use serde_json::Value;
use zeabur_catalog_engine::template;
use zeabur_catalog_format::check::StrictProblem;
use zeabur_catalog_format::common::Generate;
use zeabur_catalog_format::component::{HelmRelease, Release, Resources};
use zeabur_catalog_format::problem::{
    ComponentProblem, FieldPath, Problem, Problems, QuantityProblem, SchemaProblem, TemplateProblem,
};
use zeabur_catalog_format::values::{Values, merge, set_path};
use zeabur_catalog_format::{Catalog, Component, order};

use crate::e2e::{self, ComponentE2e};
use crate::{policy, templates};

/// The test data of each component by id.
pub(crate) type Tests = BTreeMap<String, ComponentE2e>;

/// The problems of the checkout at `root`. Schema problems come alone: the other rules read the
/// files as their types.
///
/// # Errors
///
/// A file or a schema cannot be read.
pub(crate) fn check(root: &Path) -> Result<Vec<Problem>, String> {
    let (problems, files) = schema_problems(root)?;
    if !problems.is_empty() {
        return Ok(problems);
    }
    let catalog = Catalog::read(root).map_err(|e| e.to_string())?;
    let config = policy::Config::read(root)?;
    let mut problems = Vec::new();
    let mut tests = Tests::new();
    for id in catalog.components.keys() {
        match e2e::read(root, id) {
            Ok(test) => drop(tests.insert(id.clone(), test)),
            Err(message) => {
                let mut found = Problems::new(&e2e_file(id));
                found.push(FieldPath::root(), StrictProblem::Decode { message });
                problems.extend(found.into_vec());
            }
        }
    }
    problems.extend(component_problems(&catalog, &tests));
    let null = Value::Null;
    for (id, component) in &catalog.components {
        let raw = files.get(&component_file(id)).unwrap_or(&null);
        let dir = Path::new("components").join(id);
        problems.extend(policy::component_problems(
            &config, root, &dir, component, raw,
        ));
    }
    for (id, dir) in &catalog.templates {
        let path = template_file(id);
        let mut found = Problems::new(&path);
        let checked = template::publish(id, dir)
            .and_then(|published| template::check(id, &published, &dir.manifests));
        if let Err(e) = checked {
            let message = e.to_string();
            found.push(FieldPath::root(), TemplateProblem::Broken { message });
        }
        let text = read(&root.join(&path))?;
        templates::problems(&catalog, id, dir, &text, &mut found);
        problems.extend(found.into_vec());
        let mut e2e_found = Problems::new(&template_e2e_file(id));
        match crate::render::template::e2e(root, id, dir) {
            Ok(run) if run.smoke.is_empty() => {
                e2e_found.push(FieldPath::root(), TemplateProblem::WithoutSmoke);
            }
            Ok(_) => {}
            Err(message) => e2e_found.push(FieldPath::root(), StrictProblem::Decode { message }),
        }
        problems.extend(e2e_found.into_vec());
        let raw = files.get(&path).unwrap_or(&null);
        let template_dir = Path::new("templates").join(id);
        problems.extend(policy::template_problems(
            &config,
            root,
            &template_dir,
            &dir.template,
            raw,
        ));
    }
    Ok(problems)
}

fn template_file(id: &str) -> PathBuf {
    Path::new("templates").join(id).join("template.yaml")
}

fn template_e2e_file(id: &str) -> PathBuf {
    Path::new("templates").join(id).join("e2e.yaml")
}

fn component_file(id: &str) -> PathBuf {
    Path::new("components").join(id).join("component.yaml")
}

fn e2e_file(id: &str) -> PathBuf {
    Path::new("components").join(id).join("e2e.yaml")
}

/// The files of each kind and the schema they pass.
const SCHEMAS: [(&str, &str, &str); 2] = [
    ("components", "component.yaml", "component.schema.json"),
    ("templates", "template.yaml", "template.schema.json"),
];

/// The validator of `schema`. It asserts `format`, which Draft 2020-12 only annotates by default.
pub(crate) fn validator(schema: &Value) -> Result<jsonschema::Validator, String> {
    jsonschema::options()
        .should_validate_formats(true)
        .build(schema)
        .map_err(|e| e.to_string())
}

/// The place in a file that a schema error names.
pub(crate) fn field_path(location: &jsonschema::paths::Location) -> FieldPath {
    location
        .into_iter()
        .fold(FieldPath::root(), |at, segment| match segment {
            LocationSegment::Property(key) => at.key(key),
            LocationSegment::Index(index) => at.index(index),
        })
}

/// The schema problems of each file, and each file read as it is written, by path.
fn schema_problems(root: &Path) -> Result<(Vec<Problem>, BTreeMap<PathBuf, Value>), String> {
    let mut problems = Vec::new();
    let mut files = BTreeMap::new();
    for (dir, file, schema) in SCHEMAS {
        let validator = schema_validator(root, schema)?;
        let mut ids: Vec<String> = fs::read_dir(root.join(dir))
            .map_err(|e| format!("{dir}: {e}"))?
            .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect::<Result<_, _>>()
            .map_err(|e| format!("{dir}: {e}"))?;
        ids.sort_unstable();
        for id in ids {
            let path = Path::new(dir).join(&id).join(file);
            let text = read(&root.join(&path))?;
            let mut found = Problems::new(&path);
            match serde_saphyr::from_str::<Value>(&text) {
                Ok(instance) => {
                    for error in validator.iter_errors(&instance) {
                        let message = error.to_string();
                        found.push(field_path(error.instance_path()), SchemaProblem { message });
                    }
                    files.insert(path, instance);
                }
                Err(e) => {
                    let message = e.to_string();
                    found.push(FieldPath::root(), StrictProblem::Decode { message });
                }
            }
            problems.extend(found.into_vec());
        }
    }
    Ok((problems, files))
}

/// The validator of `schema/v2/<schema>`.
fn schema_validator(root: &Path, schema: &str) -> Result<jsonschema::Validator, String> {
    let path = root.join("schema/v2").join(schema);
    let schema: Value =
        serde_json::from_str(&read(&path)?).map_err(|e| format!("{}: {e}", path.display()))?;
    validator(&schema).map_err(|e| format!("{}: {e}", path.display()))
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The problems of the components, each on its own with its test data in `tests`, and all
/// together.
pub(crate) fn component_problems(catalog: &Catalog, tests: &Tests) -> Vec<Problem> {
    let mut problems = Vec::new();
    let none = ComponentE2e::default();
    for (id, component) in &catalog.components {
        let mut found = Problems::new(&component_file(id));
        let mut e2e_found = Problems::new(&e2e_file(id));
        problems_of(catalog, id, component, &mut found);
        let test = tests.get(id).unwrap_or(&none);
        settings_problems(component, test, &mut found);
        secret_problems(component, test, &mut found, &mut e2e_found);
        problems.extend(found.into_vec());
        problems.extend(e2e_found.into_vec());
    }
    let mut together = Problems::new(Path::new("components"));
    let order_problem = catalog
        .components
        .keys()
        .find_map(|id| order::install_order(&catalog.components, id).err());
    if let Some(error) = order_problem {
        together.push(FieldPath::root(), ComponentProblem::InstallOrder { error });
    }
    problems.extend(together.into_vec());
    problems
}

fn problems_of(catalog: &Catalog, id: &str, component: &Component, found: &mut Problems) {
    let root = FieldPath::root();
    if !is_id(id) {
        found.push(root.clone(), ComponentProblem::Id);
    }
    // An installer reads a name in enable or disable as a component id first, so that id must
    // not hide another component's capability.
    if let Some(capability) = component.capability()
        && catalog
            .components
            .get(capability)
            .is_some_and(|other| other.capability() != Some(capability))
    {
        let capability = capability.to_owned();
        found.push(
            root.clone().key("provides").key("capability"),
            ComponentProblem::CapabilityIsComponent { capability },
        );
    }
    for (i, release) in component.releases.iter().enumerate() {
        if let Release::Manifest(r) = release
            && r.url_digests.len() != r.urls.len()
        {
            found.push(
                root.clone().key("releases").index(i).key("urlDigests"),
                ComponentProblem::UrlDigests { urls: r.urls.len() },
            );
        }
    }
    provision_problems(component, found);
    health_problems(component, found);
    if let Some(resources) = &component.resources {
        work_problems(resources, found);
    }
    contribution_problems(catalog, component, found);
}

/// The kinds whose readiness kstatus judges by a rule of their own [kstatus-core], as
/// `(group, kind)`. A health check of one names no condition.
///
/// [kstatus-core]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/status/core.go
const JUDGED: [(&str, &str); 5] = [
    ("apps", "Deployment"),
    ("apps", "DaemonSet"),
    ("apps", "StatefulSet"),
    ("", "Pod"),
    ("batch", "Job"),
];

/// The scope of the kinds that health checks name, as `(group, kind, namespaced)`. `render`
/// finds the scope of other kinds in the CRDs it renders.
const SCOPES: [(&str, &str, bool); 12] = [
    ("apps", "Deployment", true),
    ("apps", "DaemonSet", true),
    ("apps", "StatefulSet", true),
    ("", "Pod", true),
    ("", "Service", true),
    ("", "PersistentVolumeClaim", true),
    ("batch", "Job", true),
    ("", "Node", false),
    ("", "Namespace", false),
    ("apiregistration.k8s.io", "APIService", false),
    ("apiextensions.k8s.io", "CustomResourceDefinition", false),
    ("gateway.networking.k8s.io", "GatewayClass", false),
];

/// Whether objects of `group` and `kind` are namespaced, when [`SCOPES`] knows it.
pub(crate) fn builtin_scope(group: &str, kind: &str) -> Option<bool> {
    SCOPES
        .iter()
        .find(|(g, k, _)| *g == group && *k == kind)
        .map(|(_, _, namespaced)| *namespaced)
}

/// The `namespace` of each health check against the scope of its kind, as `scope` gives it by
/// group and kind.
pub(crate) fn health_scope_problems(
    component: &Component,
    scope: impl Fn(&str, &str) -> Option<bool>,
    found: &mut Problems,
) {
    for (i, check) in component.health.iter().enumerate() {
        let r = &check.resource;
        let at = FieldPath::root().key("health").index(i).key("resource");
        let kind = r.kind.clone();
        match (scope(r.group(), &r.kind), &r.namespace) {
            (Some(true), None) => {
                found.push(at, ComponentProblem::HealthWithoutNamespace { kind });
            }
            (Some(false), Some(_)) => found.push(
                at.key("namespace"),
                ComponentProblem::HealthClusterScoped { kind },
            ),
            _ => {}
        }
    }
}

/// The health checks of `component`: no `condition` where kstatus judges, and a `namespace`
/// that fits the scope of each kind of [`SCOPES`].
fn health_problems(component: &Component, found: &mut Problems) {
    for (i, check) in component.health.iter().enumerate() {
        let r = &check.resource;
        if check.condition.is_some() && JUDGED.contains(&(r.group(), r.kind.as_str())) {
            let at = FieldPath::root().key("health").index(i).key("condition");
            let kind = r.kind.clone();
            found.push(at, ComponentProblem::ConditionJudged { kind });
        }
    }
    health_scope_problems(component, builtin_scope, found);
}

/// Whether `id` names a component or template: lowercase words joined by single hyphens.
pub(crate) fn is_id(id: &str) -> bool {
    id.split('-').all(|word| {
        !word.is_empty()
            && word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

/// What `provides` and `internalCRDs` name, against the component's own CRDs and namespaces.
fn provision_problems(component: &Component, found: &mut Problems) {
    let root = FieldPath::root();
    let owns = |namespace: &str| {
        component
            .releases
            .iter()
            .any(|r| r.namespace() == Some(namespace))
    };
    if let Some(registry) = component
        .provides
        .as_ref()
        .and_then(|p| p.registry.as_ref())
        && let Some(namespace) = &registry.ca_secret_ref.namespace
        && !owns(namespace)
    {
        let at = root
            .clone()
            .key("provides")
            .key("registry")
            .key("caSecretRef");
        let namespace = namespace.clone();
        found.push(
            at.key("namespace"),
            ComponentProblem::CaNamespace { namespace },
        );
    }
    for (i, crd) in component.internal_crds.iter().enumerate() {
        if !component.detection.crds.contains(crd) {
            let crd = crd.clone();
            found.push(
                root.clone().key("internalCRDs").index(i),
                ComponentProblem::InternalCrd { crd },
            );
        }
    }
}

/// The problems of the `settings` and `generated` of each chart release of `component`, whose
/// test data is `test`.
fn settings_problems(component: &Component, test: &ComponentE2e, found: &mut Problems) {
    for (i, release) in component.releases.iter().enumerate() {
        let Some(helm) = release.helm() else {
            continue;
        };
        let at = FieldPath::root().key("releases").index(i);
        if !helm.settings.is_empty() {
            release_settings(helm, test, &at, found);
        }
        suggestion_problems(helm, test, &at, found);
        for (j, generated) in helm.generated.iter().enumerate() {
            let mut values = helm.values.clone();
            if let Err(error) = set_path(&mut values, &generated.path, Value::Null) {
                let at = at.clone().key("generated").index(j).key("path");
                found.push(at, ComponentProblem::GeneratedPath { error });
            }
        }
    }
}

/// The problems of the `settings` of `release`, at `at`: it must be a JSON Schema, describe each
/// setting, and pass the values CI installs with.
fn release_settings(
    release: &HelmRelease,
    test: &ComponentE2e,
    at: &FieldPath,
    found: &mut Problems,
) {
    let settings = Value::Object(release.settings.clone());
    let at_settings = at.clone().key("settings");
    if let Err(error) = jsonschema::draft202012::meta::validate(&settings) {
        let message = error.to_string();
        let at = at_settings.clone().join(field_path(error.instance_path()));
        found.push(at, ComponentProblem::Settings { message });
        return;
    }
    let validator = match settings_validator(&release.settings) {
        Ok(validator) => validator,
        Err(message) => {
            found.push(at_settings, ComponentProblem::Settings { message });
            return;
        }
    };
    undescribed(&settings, &at_settings, found);
    let values = Value::Object(test.release_values(release, Values::new()));
    for error in validator.iter_errors(&values) {
        let message = error.to_string();
        let at = at
            .clone()
            .key("values")
            .join(field_path(error.instance_path()));
        found.push(at, ComponentProblem::OutsideSettings { message });
    }
}

/// The path of the first `null` in `value`, if any.
fn null_path(value: &Value) -> Option<FieldPath> {
    match value {
        Value::Null => Some(FieldPath::root()),
        Value::Object(map) => map
            .iter()
            .find_map(|(k, v)| Some(FieldPath::root().key(k).join(null_path(v)?))),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(i, v)| Some(FieldPath::root().index(i).join(null_path(v)?))),
        Value::Bool(_) | Value::Number(_) | Value::String(_) => None,
    }
}

/// The problems of the `suggestions` of `release`, at `at`: each has its own name and node
/// count, and its values over the values CI installs with pass the release's `settings`, since
/// Zeabur writes them into the person's layer.
fn suggestion_problems(
    release: &HelmRelease,
    test: &ComponentE2e,
    at: &FieldPath,
    found: &mut Problems,
) {
    let mut names = BTreeSet::new();
    let mut counts = BTreeSet::new();
    let validator = (!release.suggestions.is_empty())
        .then(|| settings_validator(&release.settings))
        .transpose();
    for (i, suggestion) in release.suggestions.iter().enumerate() {
        let at = at.clone().key("suggestions").index(i);
        if !names.insert(suggestion.name.as_str()) {
            let what = format!("the name {}", suggestion.name);
            found.push(
                at.clone().key("name"),
                ComponentProblem::SuggestionTwice { what },
            );
        }
        if !counts.insert(suggestion.nodes) {
            let what = format!("nodes {}", suggestion.nodes);
            found.push(
                at.clone().key("nodes"),
                ComponentProblem::SuggestionTwice { what },
            );
        }
        if let Some(path) = null_path(&Value::Object(suggestion.values.clone())) {
            let message = "a suggestion only sets values, so it holds no null".to_owned();
            found.push(
                at.clone().key("values").join(path),
                ComponentProblem::SuggestionOutsideSettings { message },
            );
        }
        let validator = match (&validator, release.settings.is_empty()) {
            (_, true) => {
                let message = "the release has no settings".to_owned();
                found.push(at, ComponentProblem::SuggestionOutsideSettings { message });
                continue;
            }
            (Ok(Some(validator)), false) => validator,
            // `release_settings` reports a schema that does not build.
            _ => continue,
        };
        let mut values = test.release_values(release, Values::new());
        merge(&mut values, suggestion.values.clone());
        let values = Value::Object(values);
        for error in validator.iter_errors(&values) {
            let message = error.to_string();
            let at = at
                .clone()
                .key("values")
                .join(field_path(error.instance_path()));
            found.push(at, ComponentProblem::SuggestionOutsideSettings { message });
        }
    }
}

/// The validator of a release's `settings`, a JSON Schema of draft 2020-12 that asserts `format`.
pub(crate) fn settings_validator(settings: &Values) -> Result<jsonschema::Validator, String> {
    jsonschema::draft202012::options()
        .should_validate_formats(true)
        .build(&Value::Object(settings.clone()))
        .map_err(|e| e.to_string())
}

/// Adds a problem for each setting below `schema`, at `at`, that holds no other setting and has
/// no `description`. A setting holds others through `properties`, `items`, `prefixItems` or an
/// `additionalProperties` schema.
fn undescribed(schema: &Value, at: &FieldPath, found: &mut Problems) {
    let Value::Object(schema) = schema else {
        return;
    };
    let mut children: Vec<(FieldPath, &Value)> = Vec::new();
    if let Some(Value::Object(properties)) = schema.get("properties") {
        let at = at.clone().key("properties");
        children.extend(
            properties
                .iter()
                .map(|(k, v)| (at.clone().key(k.as_str()), v)),
        );
    }
    if let Some(Value::Array(items)) = schema.get("prefixItems") {
        let at = at.clone().key("prefixItems");
        children.extend(
            items
                .iter()
                .enumerate()
                .map(|(i, v)| (at.clone().index(i), v)),
        );
    }
    for key in ["items", "additionalProperties"] {
        if let Some(child @ Value::Object(_)) = schema.get(key) {
            children.push((at.clone().key(key), child));
        }
    }
    for (at, child) in children {
        let holds_others = match child {
            Value::Object(child) => ["properties", "items", "prefixItems", "additionalProperties"]
                .iter()
                .any(|key| matches!(child.get(*key), Some(Value::Object(_) | Value::Array(_)))),
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_) => false,
        };
        if holds_others {
            undescribed(child, &at, found);
        } else if !matches!(child, Value::Object(c) if matches!(c.get("description"), Some(Value::String(d)) if !d.trim().is_empty()))
        {
            found.push(at, ComponentProblem::SettingWithoutDescription);
        }
    }
}

/// The problems of the `secrets` of `component` in its file, and of the test Secrets of `test`
/// in its `e2e.yaml`.
fn secret_problems(
    component: &Component,
    test: &ComponentE2e,
    found: &mut Problems,
    e2e_found: &mut Problems,
) {
    for (i, secret) in component.secrets.iter().enumerate() {
        let at = FieldPath::root().key("secrets").index(i);
        if matches!(secret.generate, Some(g) if !matches!(g, Generate::Random { .. })) {
            found.push(
                at.clone().key("generate"),
                ComponentProblem::SecretNotRandom,
            );
        }
        let reference = &secret.secret_ref;
        if secret.required && test.secret(&reference.name, &reference.key).is_none() {
            found.push(at, ComponentProblem::SecretWithoutTestValue);
        }
    }
    for release in test.values.keys() {
        if component.release(release).and_then(Release::helm).is_none() {
            let at = FieldPath::root().key("values").key(release.as_str());
            let release = release.clone();
            e2e_found.push(at, ComponentProblem::UnknownTestRelease { release });
        }
    }
    for (name, keys) in &test.secrets {
        for key in keys.keys() {
            let declared = component
                .secrets
                .iter()
                .any(|s| s.secret_ref.name == *name && s.secret_ref.key == *key);
            if !declared {
                let at = FieldPath::root()
                    .key("secrets")
                    .key(name.as_str())
                    .key(key.as_str());
                let (name, key) = (name.clone(), key.clone());
                e2e_found.push(at, ComponentProblem::UnknownTestSecret { name, key });
            }
        }
    }
}

fn work_problems(resources: &Resources, found: &mut Problems) {
    let mut seen = Vec::new();
    for (i, work) in resources.work.iter().enumerate() {
        let at = FieldPath::root().key("resources").key("work").index(i);
        if seen.contains(&work.name.as_str()) {
            let name = work.name.clone();
            found.push(at.clone().key("name"), ComponentProblem::WorkTwice { name });
        }
        seen.push(&work.name);
        for (field, quantities) in [
            ("requests", &work.requests),
            ("limits", &work.limits),
            ("use", &work.uses),
        ] {
            let values = quantities.iter().flat_map(|q| {
                [("cpu", &q.cpu), ("memory", &q.memory)]
                    .into_iter()
                    .filter_map(|(resource, value)| Some((resource, value.as_deref()?)))
            });
            for (resource, value) in values {
                if let Err(e) = above_zero(value) {
                    let at = at.clone().key(field).key(resource);
                    found.push(at, ComponentProblem::Quantity(e));
                }
            }
        }
    }
}

/// A Kubernetes quantity [quantity], such as `256Mi` or `100m`.
///
/// [quantity]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/quantity/
const QUANTITY: &str =
    r"\A[+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)(([KMGTPE]i)|[numkMGTPE]|([eE][+-]?[0-9]+))?\z";

/// Whether `value` is a quantity above zero.
fn above_zero(value: &str) -> Result<(), QuantityProblem> {
    let not_a_quantity = || QuantityProblem::NotAQuantity {
        value: value.to_owned(),
    };
    // QUANTITY is a constant that a test compiles, so it does not fail here.
    let quantity = Regex::new(QUANTITY).ok();
    let Some(number) = quantity
        .as_ref()
        .and_then(|q| q.captures(value))
        .and_then(|c| c.get(1))
    else {
        return Err(not_a_quantity());
    };
    if value.starts_with('-') || !number.as_str().bytes().any(|b| matches!(b, b'1'..=b'9')) {
        return Err(QuantityProblem::NotAboveZero {
            value: value.to_owned(),
        });
    }
    Ok(())
}

fn contribution_problems(catalog: &Catalog, component: &Component, found: &mut Problems) {
    let at = FieldPath::root().key("contributes");
    // An installer finds the contributors it installed by their Helm releases.
    if !component.contributes.is_empty() && !component.releases.iter().any(|r| r.helm().is_some()) {
        found.push(at.clone(), ComponentProblem::ContributorWithoutHelm);
    }
    for (i, contribution) in component.contributes.iter().enumerate() {
        let at = at.clone().index(i).key("target");
        let target = &contribution.target;
        match catalog.components.get(&target.component) {
            None => found.push(
                at.key("component"),
                ComponentProblem::UnknownTarget {
                    component: target.component.clone(),
                },
            ),
            Some(other) if other.release(&target.release).is_none() => found.push(
                at.key("release"),
                ComponentProblem::UnknownTargetRelease {
                    component: target.component.clone(),
                    release: target.release.clone(),
                },
            ),
            Some(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_catalog_format::component::Health;
    use zeabur_catalog_format::problem::ProblemKind;

    use super::*;

    fn root() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
    }

    fn catalog() -> Catalog {
        Catalog::read(root()).unwrap()
    }

    #[test]
    fn the_repository_has_no_problems() {
        assert_eq!(check(root()).unwrap(), Vec::new());
    }

    /// The test data of every component of the repository.
    fn tests(catalog: &Catalog) -> Tests {
        catalog
            .components
            .keys()
            .map(|id| (id.clone(), e2e::read(root(), id).unwrap()))
            .collect()
    }

    /// The problems of the repository with `edit` made to one component.
    fn problems(id: &str, edit: impl FnOnce(&mut Component)) -> Vec<Problem> {
        problems_with(id, edit, |_| {})
    }

    /// The problems of the repository with `edit` made to one component and `edit_test` to its
    /// test data.
    fn problems_with(
        id: &str,
        edit: impl FnOnce(&mut Component),
        edit_test: impl FnOnce(&mut ComponentE2e),
    ) -> Vec<Problem> {
        let mut catalog = catalog();
        let mut tests = tests(&catalog);
        edit(catalog.components.get_mut(id).unwrap());
        edit_test(tests.get_mut(id).unwrap());
        component_problems(&catalog, &tests)
    }

    fn problem(file: PathBuf, at: FieldPath, kind: ComponentProblem) -> Problem {
        Problem {
            file,
            at,
            kind: kind.into(),
        }
    }

    #[test]
    fn the_schemas_assert_formats() {
        let schema: Value =
            serde_json::from_str(&read(&root().join("schema/v2/component.schema.json")).unwrap())
                .unwrap();
        let validator = validator(&schema).unwrap();
        let mut component: Value = serde_saphyr::from_str(
            &read(&root().join("components/traefik/component.yaml")).unwrap(),
        )
        .unwrap();
        assert!(validator.is_valid(&component));
        component["metadata"]["homepage"] = Value::from("not a URL");
        assert!(!validator.is_valid(&component));
    }

    #[test]
    fn a_service_memory_writes_kilo_as_lowercase_k() {
        let file: Value = serde_json::from_str(
            &read(&root().join("schema/v2/template-file.schema.json")).unwrap(),
        )
        .unwrap();
        let schema = json!({"$defs": file["$defs"], "$ref": "#/$defs/Service"});
        let validator = validator(&schema).unwrap();
        let mut service = json!({
            "name": "app",
            "podSecurity": "restricted",
            "resources": {
                "requests": {"cpu": "10m", "memory": "64Mi"},
                "limits": {"cpu": "100m", "memory": "128Mi"},
            },
        });
        assert!(validator.is_valid(&service));
        service["resources"]["requests"]["memory"] = Value::from("64k");
        assert!(validator.is_valid(&service));
        service["resources"]["requests"]["memory"] = Value::from("64K");
        assert!(!validator.is_valid(&service));
    }

    /// Whether the file at `path`, with `edit` made to its text, passes `schema/v2/<schema>`.
    fn valid_with(schema: &str, path: &str, edit: (&str, &str)) -> bool {
        let text = read(&root().join(path)).unwrap();
        assert!(text.contains(edit.0), "{path} has no {:?}", edit.0);
        let file: Value = serde_saphyr::from_str(&text.replacen(edit.0, edit.1, 1)).unwrap();
        schema_validator(root(), schema).unwrap().is_valid(&file)
    }

    #[test]
    fn a_component_secret_ref_names_its_namespace() {
        let (schema, path) = ("component.schema.json", "components/velero/component.yaml");
        let input = "secretRef: {name: velero-credentials, key: cloud, namespace: velero}";
        assert!(valid_with(schema, path, (input, input)));
        let without = "secretRef: {name: velero-credentials, key: cloud}";
        assert!(!valid_with(schema, path, (input, without)));

        let path = "components/zeabur-builder/component.yaml";
        let ca = "caSecretRef: {name: registry-ca, key: ca.crt, namespace: builder-system}";
        assert!(valid_with(schema, path, (ca, ca)));
        let without = "caSecretRef: {name: registry-ca, key: ca.crt}";
        assert!(!valid_with(schema, path, (ca, without)));
    }

    #[test]
    fn a_template_secret_ref_does_not_name_a_namespace() {
        let (schema, path) = (
            "template.schema.json",
            "templates/browserless/template.yaml",
        );
        let input = "secretRef: {name: browserless-secrets, key: token}";
        assert!(valid_with(schema, path, (input, input)));
        let with = "secretRef: {name: browserless-secrets, key: token, namespace: other}";
        assert!(!valid_with(schema, path, (input, with)));
    }

    #[test]
    fn a_capability_must_not_be_the_id_of_another_component() {
        let got = problems("traefik", |c| {
            c.provides.as_mut().unwrap().capability = Some("cert-manager".to_owned());
        });
        let want = problem(
            component_file("traefik"),
            FieldPath::root().key("provides").key("capability"),
            ComponentProblem::CapabilityIsComponent {
                capability: "cert-manager".to_owned(),
            },
        );
        assert!(got.contains(&want), "{got:?}");
    }

    /// The settings of the local-path-provisioner release, after `edit`.
    fn local_path_settings(edit: impl FnOnce(&mut Values)) -> impl FnOnce(&mut Component) {
        |c| {
            let Release::Helm(helm) = &mut c.releases[0] else {
                panic!("local-path-provisioner has one chart release");
            };
            edit(&mut helm.settings);
        }
    }

    fn settings_at(rest: &[&str]) -> FieldPath {
        rest.iter().fold(
            FieldPath::root().key("releases").index(0).key("settings"),
            |at, key| at.key(*key),
        )
    }

    #[test]
    fn settings_must_be_a_json_schema() {
        let got = problems(
            "local-path-provisioner",
            local_path_settings(|s| {
                s.insert(
                    "properties".to_owned(),
                    json!({"replicaCount": {"type": "number-ish"}}),
                );
            }),
        );
        assert!(
            got.iter().any(|p| matches!(
                &p.kind,
                ProblemKind::Component(ComponentProblem::Settings { .. })
            ) && p.at == settings_at(&["properties", "replicaCount", "type"])),
            "{got:?}"
        );
    }

    #[test]
    fn the_values_must_pass_the_settings() {
        // The release sets reclaimPolicy to Delete, which this schema refuses.
        let got = problems(
            "local-path-provisioner",
            local_path_settings(|s| {
                s["properties"]["storageClass"]["properties"]["reclaimPolicy"]["enum"] =
                    json!(["Retain"]);
            }),
        );
        let at = FieldPath::root()
            .key("releases")
            .index(0)
            .key("values")
            .key("storageClass")
            .key("reclaimPolicy");
        assert!(
            got.iter().any(|p| p.at == at
                && matches!(
                    &p.kind,
                    ProblemKind::Component(ComponentProblem::OutsideSettings { .. })
                )),
            "{got:?}"
        );
    }

    /// The first release of Longhorn, which has suggestions, after `edit`.
    fn longhorn(edit: impl FnOnce(&mut HelmRelease)) -> impl FnOnce(&mut Component) {
        |c| {
            let Release::Helm(helm) = &mut c.releases[0] else {
                panic!("longhorn's first release is a chart");
            };
            edit(helm);
        }
    }

    fn suggestion_at(i: usize) -> FieldPath {
        FieldPath::root()
            .key("releases")
            .index(0)
            .key("suggestions")
            .index(i)
    }

    #[test]
    fn a_suggestion_must_pass_the_settings() {
        let got = problems(
            "longhorn",
            longhorn(|h| {
                h.suggestions[1].values =
                    serde_json::from_value(json!({"defaultSettings": {"defaultReplicaCount": 30}}))
                        .unwrap();
            }),
        );
        let at = suggestion_at(1)
            .key("values")
            .key("defaultSettings")
            .key("defaultReplicaCount");
        assert!(
            got.iter().any(|p| p.at == at
                && matches!(
                    &p.kind,
                    ProblemKind::Component(ComponentProblem::SuggestionOutsideSettings { .. })
                )),
            "{got:?}"
        );
    }

    #[test]
    fn a_suggestion_holds_no_null() {
        let got = problems(
            "longhorn",
            longhorn(|h| {
                h.suggestions[0].values = serde_json::from_value(
                    json!({"defaultSettings": {"defaultReplicaCount": 2, "upgradeChecker": null}}),
                )
                .unwrap();
            }),
        );
        let at = suggestion_at(0)
            .key("values")
            .key("defaultSettings")
            .key("upgradeChecker");
        assert!(
            got.iter().any(|p| p.at == at
                && matches!(
                    &p.kind,
                    ProblemKind::Component(ComponentProblem::SuggestionOutsideSettings { message })
                        if message.contains("null")
                )),
            "{got:?}"
        );
    }

    #[test]
    fn a_suggestion_needs_settings_and_its_own_name_and_node_count() {
        let got = problems(
            "longhorn",
            longhorn(|h| {
                let mut again = h.suggestions[0].clone();
                again.values = Values::new();
                h.suggestions.push(again);
                h.settings = Values::new();
            }),
        );
        let twice = |at: FieldPath| {
            got.iter().any(|p| {
                p.at == at
                    && matches!(
                        &p.kind,
                        ProblemKind::Component(ComponentProblem::SuggestionTwice { .. })
                    )
            })
        };
        assert!(twice(suggestion_at(2).key("name")), "{got:?}");
        assert!(twice(suggestion_at(2).key("nodes")), "{got:?}");
        assert!(
            got.iter().any(|p| p.at == suggestion_at(0)
                && matches!(
                    &p.kind,
                    ProblemKind::Component(ComponentProblem::SuggestionOutsideSettings { .. })
                )),
            "{got:?}"
        );
    }

    #[test]
    fn a_required_setting_takes_its_value_from_e2e_yaml() {
        // Velero's location is optional; require it, as a component with a required setting does.
        let require = |c: &mut Component| {
            let Release::Helm(helm) = &mut c.releases[0] else {
                panic!("velero has one chart release");
            };
            helm.settings
                .insert("required".to_owned(), json!(["configuration"]));
            helm.settings["properties"]["configuration"]["required"] =
                json!(["backupStorageLocation"]);
            helm.settings["properties"]["configuration"]["properties"]["backupStorageLocation"]["minItems"] =
                json!(1);
        };
        let got = problems_with("velero", require, |t| drop(t.values.remove("velero")));
        assert!(
            got.iter().any(|p| matches!(
                &p.kind,
                ProblemKind::Component(ComponentProblem::OutsideSettings { message })
                    if message.contains("less than 1 item")
            )),
            "{got:?}"
        );
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the settings are a JSON Schema, which no type holds"
    )]
    fn every_setting_has_a_description() {
        let got = problems(
            "local-path-provisioner",
            local_path_settings(|s| {
                s["properties"]["storageClass"]["properties"]["defaultClass"]
                    .as_object_mut()
                    .unwrap()
                    .remove("description");
            }),
        );
        let want = problem(
            component_file("local-path-provisioner"),
            settings_at(&["properties", "storageClass", "properties", "defaultClass"]),
            ComponentProblem::SettingWithoutDescription,
        );
        assert_eq!(got, [want]);
    }

    #[test]
    fn undescribed_finds_leaves_in_lists_and_maps() {
        let schema = json!({"type": "object", "properties": {
            "list": {"type": "array", "items": {"type": "object", "properties": {
                "described": {"type": "string", "description": "A name."},
                "bare": {"type": "string"},
            }}},
            "pair": {"type": "array", "prefixItems": [{"type": "string"}]},
            "labels": {"type": "object", "additionalProperties": {"type": "string"}},
            "map": {"type": "object", "description": "Any keys."},
        }});
        let mut found = Problems::new(Path::new("c.yaml"));
        undescribed(&schema, &FieldPath::root(), &mut found);
        let at: Vec<String> = found.into_vec().iter().map(|p| p.at.to_string()).collect();
        assert_eq!(
            at,
            [
                "properties.labels.additionalProperties",
                "properties.list.items.properties.bare",
                "properties.pair.prefixItems[0]",
            ]
        );
    }

    #[test]
    fn a_generated_path_fits_the_values() {
        let got = problems("zeabur-builder", |c| {
            let Some(Release::Helm(zot)) = c.releases.iter_mut().find(|r| r.name() == Some("zot"))
            else {
                panic!("zeabur-builder has a zot release");
            };
            zot.generated[0].path = "image.repository.inner".to_owned();
        });
        assert!(
            got.iter().any(|p| matches!(
                &p.kind,
                ProblemKind::Component(ComponentProblem::GeneratedPath { .. })
            )),
            "{got:?}"
        );
    }

    #[test]
    fn a_required_secret_has_a_value_in_e2e_yaml() {
        let got = problems_with("tailscale-operator", |_| {}, |t| t.secrets.clear());
        let want = problem(
            component_file("tailscale-operator"),
            FieldPath::root().key("secrets").index(0),
            ComponentProblem::SecretWithoutTestValue,
        );
        assert!(got.contains(&want), "{got:?}");
    }

    #[test]
    fn test_data_names_only_what_the_component_has() {
        let got = problems_with(
            "tailscale-operator",
            |_| {},
            |t| {
                t.values.insert("operator-typo".to_owned(), Values::new());
                t.secrets
                    .get_mut("operator-oauth")
                    .unwrap()
                    .insert("client-id".to_owned(), "x".to_owned());
            },
        );
        let file = e2e_file("tailscale-operator");
        let want = [
            problem(
                file.clone(),
                FieldPath::root().key("values").key("operator-typo"),
                ComponentProblem::UnknownTestRelease {
                    release: "operator-typo".to_owned(),
                },
            ),
            problem(
                file,
                FieldPath::root()
                    .key("secrets")
                    .key("operator-oauth")
                    .key("client-id"),
                ComponentProblem::UnknownTestSecret {
                    name: "operator-oauth".to_owned(),
                    key: "client-id".to_owned(),
                },
            ),
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn a_secret_is_required_or_generated_not_both() {
        let (schema, path) = (
            "component.schema.json",
            "components/tailscale-operator/component.yaml",
        );
        let required = "    required: true\n";
        assert!(valid_with(schema, path, (required, required)));
        let both = "    required: true\n    generate: {type: random, bytes: 32, encoding: hex}\n";
        assert!(!valid_with(schema, path, (required, both)));
    }

    #[test]
    fn a_secret_is_generated_as_random_bytes() {
        let got = problems("crowdsec", |c| {
            c.secrets[0].generate = Some(Generate::ClusterIp);
        });
        let want = problem(
            component_file("crowdsec"),
            FieldPath::root().key("secrets").index(0).key("generate"),
            ComponentProblem::SecretNotRandom,
        );
        assert_eq!(got, [want]);
    }

    #[test]
    fn a_contributor_needs_a_helm_release() {
        let got = problems("crowdsec", |c| c.releases.retain(|r| r.helm().is_none()));
        let want = problem(
            component_file("crowdsec"),
            FieldPath::root().key("contributes"),
            ComponentProblem::ContributorWithoutHelm,
        );
        assert!(got.contains(&want), "{got:?}");
    }

    #[test]
    fn a_requirement_must_name_a_component() {
        let got = problems("traefik", |c| {
            c.requires = vec![zeabur_catalog_format::common::Reference::Component(
                "no-such-component".to_owned(),
            )];
        });
        let want = problem(
            PathBuf::from("components"),
            FieldPath::root(),
            ComponentProblem::InstallOrder {
                error: order::OrderError::UnknownComponent {
                    by: "traefik".to_owned(),
                    id: "no-such-component".to_owned(),
                },
            },
        );
        assert!(got.contains(&want), "{got:?}");
    }

    #[test]
    fn provisions_only_its_own_crds_and_namespaces() {
        let got = problems("zeabur-builder", |c| {
            c.provides
                .as_mut()
                .unwrap()
                .registry
                .as_mut()
                .unwrap()
                .ca_secret_ref
                .namespace = Some("default".to_owned());
        });
        let want = problem(
            component_file("zeabur-builder"),
            FieldPath::root()
                .key("provides")
                .key("registry")
                .key("caSecretRef")
                .key("namespace"),
            ComponentProblem::CaNamespace {
                namespace: "default".to_owned(),
            },
        );
        assert!(got.contains(&want), "{got:?}");
        let got = problems("zeabur-builder", |c| {
            c.internal_crds = vec!["other.example.com".to_owned()];
        });
        let want = problem(
            component_file("zeabur-builder"),
            FieldPath::root().key("internalCRDs").index(0),
            ComponentProblem::InternalCrd {
                crd: "other.example.com".to_owned(),
            },
        );
        assert!(got.contains(&want), "{got:?}");
    }

    /// A change to a health check.
    type Edit<'a> = dyn Fn(&mut Value) + 'a;

    /// Whether the schema accepts component `id` with `field` set to `value`.
    fn accepts(id: &str, field: &str, value: Value) -> bool {
        let path = root().join(format!("components/{id}/component.yaml"));
        let mut component: Value = serde_saphyr::from_str(&read(&path).unwrap()).unwrap();
        component[field] = value;
        schema_validator(root(), "component.schema.json")
            .unwrap()
            .is_valid(&component)
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the cases are files the schema must refuse, which no type can hold"
    )]
    fn a_health_check_names_its_objects_one_way() {
        let health = |edit: &dyn Fn(&mut Value)| {
            let mut check = json!({
                "name": "controller",
                "resource": {"apiVersion": "apps/v1", "kind": "Deployment", "namespace": "traefik", "name": "traefik"},
                "timeout": "60s",
                "advice": "Check the pods.",
            });
            edit(&mut check);
            json!([check])
        };
        let unname = |h: &mut Value| {
            h["resource"].as_object_mut().unwrap().remove("name");
        };
        let api_service = |h: &mut Value| {
            h["resource"] = json!({"apiVersion": "apiregistration.k8s.io/v1", "kind": "APIService", "name": "v1beta1.metrics.k8s.io"});
            h["condition"] = json!("Available");
        };
        let cases: &[(&str, bool, &Edit<'_>)] = &[
            ("by name", true, &|_| {}),
            ("by labels", true, &|h| {
                unname(h);
                h["resource"]["selector"] =
                    json!({"matchLabels": {"app.kubernetes.io/name": "traefik"}});
            }),
            ("by expressions", true, &|h| {
                unname(h);
                h["resource"]["selector"] = json!({"matchExpressions": [
                    {"key": "tier", "operator": "In", "values": ["api"]},
                    {"key": "legacy", "operator": "DoesNotExist"},
                ]});
            }),
            ("empty selector, every object", true, &|h| {
                unname(h);
                h["resource"]["selector"] = json!({});
            }),
            ("any kind", true, &|h| {
                h["resource"]["apiVersion"] = json!("example.com/v1alpha1");
                h["resource"]["kind"] = json!("Widget");
            }),
            ("APIService with a condition", true, &api_service),
            ("APIService without a condition", false, &|h| {
                api_service(h);
                h.as_object_mut().unwrap().remove("condition");
            }),
            ("GatewayClass without a condition", false, &|h| {
                h["resource"] = json!({"apiVersion": "gateway.networking.k8s.io/v1", "kind": "GatewayClass", "name": "traefik"});
            }),
            ("name and selector", false, &|h| {
                h["resource"]["selector"] = json!({});
            }),
            ("no object", false, &unname),
            ("all", false, &|h| {
                unname(h);
                h["resource"]["all"] = json!(true);
            }),
            ("selector as a map", false, &|h| {
                unname(h);
                h["resource"]["selector"] = json!({"app.kubernetes.io/name": "traefik"});
            }),
            ("In without values", false, &|h| {
                unname(h);
                h["resource"]["selector"] =
                    json!({"matchExpressions": [{"key": "tier", "operator": "In"}]});
            }),
            ("Exists with values", false, &|h| {
                unname(h);
                h["resource"]["selector"] = json!({"matchExpressions": [
                    {"key": "tier", "operator": "Exists", "values": ["api"]},
                ]});
            }),
            ("no apiVersion", false, &|h| {
                h["resource"].as_object_mut().unwrap().remove("apiVersion");
            }),
            ("kind with a group", false, &|h| {
                h["resource"]["kind"] = json!("Node.longhorn.io");
            }),
            ("no advice", false, &|h| {
                h.as_object_mut().unwrap().remove("advice");
            }),
            ("no timeout", false, &|h| {
                h.as_object_mut().unwrap().remove("timeout");
            }),
            ("kubectl arguments", false, &|h| {
                h["wait"] = json!(["--for=condition=Ready", "pod"]);
            }),
        ];
        for (name, ok, edit) in cases {
            assert_eq!(accepts("traefik", "health", health(edit)), *ok, "{name}");
        }
    }

    /// The first health check of `id` with `edit` made to it.
    fn health_problems_of(id: &str, edit: impl FnOnce(&mut Health)) -> Vec<Problem> {
        problems(id, |c| edit(&mut c.health[0]))
    }

    #[test]
    fn kstatus_judges_a_workload_without_a_condition() {
        for (api_version, kind) in [
            ("apps/v1", "Deployment"),
            ("apps/v1", "DaemonSet"),
            ("apps/v1", "StatefulSet"),
            ("v1", "Pod"),
            ("batch/v1", "Job"),
        ] {
            let got = health_problems_of("cert-manager", |h| {
                api_version.clone_into(&mut h.resource.api_version);
                kind.clone_into(&mut h.resource.kind);
                h.condition = Some("Available".to_owned());
            });
            let want = problem(
                component_file("cert-manager"),
                FieldPath::root().key("health").index(0).key("condition"),
                ComponentProblem::ConditionJudged {
                    kind: kind.to_owned(),
                },
            );
            assert!(got.contains(&want), "{kind}: {got:?}");
        }
        // A custom resource of the same name is not judged.
        let got = health_problems_of("cert-manager", |h| {
            "example.com/v1".clone_into(&mut h.resource.api_version);
            h.condition = Some("Ready".to_owned());
        });
        assert_eq!(got, Vec::new());
    }

    #[test]
    fn a_health_check_names_a_namespace_by_the_scope_of_its_kind() {
        let at = || FieldPath::root().key("health").index(0).key("resource");
        let got = health_problems_of("cert-manager", |h| h.resource.namespace = None);
        let want = problem(
            component_file("cert-manager"),
            at(),
            ComponentProblem::HealthWithoutNamespace {
                kind: "Deployment".to_owned(),
            },
        );
        assert_eq!(got, vec![want]);

        let got = health_problems_of("metrics-server", |h| {
            h.resource.namespace = Some("kube-system".to_owned());
        });
        let want = problem(
            component_file("metrics-server"),
            at().key("namespace"),
            ComponentProblem::HealthClusterScoped {
                kind: "APIService".to_owned(),
            },
        );
        assert_eq!(got, vec![want]);

        // The scope of a custom resource comes from its CRD in the render.
        let got = health_problems_of("longhorn", |h| h.resource.namespace = None);
        assert_eq!(got, Vec::new());
    }

    #[test]
    fn test_data_holds_smoke_checks_of_known_fields() {
        let read = |text: &str| serde_saphyr::from_str::<ComponentE2e>(text).map(|e| e.smoke.len());
        let smoke = "smoke:\n  - name: x\n    wait: [{resource: deployment/web, namespace: x}]\n";
        assert_eq!(read(smoke).ok(), Some(1));
        assert!(read(&smoke.replace("namespace:", "namepsace:")).is_err());
    }

    #[test]
    fn a_template_has_a_smoke_check() {
        let dir = std::env::temp_dir().join(format!("template-smoke-{}", std::process::id()));
        let app = dir.join("templates/app");
        fs::create_dir_all(&app).unwrap();
        let template = catalog().templates.into_values().next().unwrap();
        let smoke = |text: &str| {
            fs::write(app.join("e2e.yaml"), text).unwrap();
            crate::render::template::e2e(&dir, "app", &template).map(|run| run.smoke.len())
        };
        let one = "smoke:\n  - {name: ready, resource: deployment/app, timeout: 60s}\n";
        let none = smoke("s3: false\n");
        let found = smoke(one);
        let unknown = smoke(&one.replace("timeout", "timout"));
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(none, Ok(0));
        assert_eq!(found, Ok(1));
        assert!(unknown.is_err());
    }

    #[test]
    fn quantities_are_above_zero() {
        for ok in ["1", "100m", "0.5", "256Mi", "1e3", "+1"] {
            assert_eq!(above_zero(ok), Ok(()), "{ok}");
        }
        for bad in ["0", "0m", "-1", "0.0"] {
            let value = bad.to_owned();
            assert_eq!(
                above_zero(bad),
                Err(QuantityProblem::NotAboveZero { value })
            );
        }
        for bad in ["abc", "1Mb", ""] {
            let value = bad.to_owned();
            assert_eq!(
                above_zero(bad),
                Err(QuantityProblem::NotAQuantity { value })
            );
        }
    }

    #[test]
    fn ids_are_lowercase_words() {
        for ok in ["traefik", "cert-manager", "k8s-1"] {
            assert!(is_id(ok), "{ok}");
        }
        for bad in ["Traefik", "cert--manager", "-a", "a-", "", "a_b"] {
            assert!(!is_id(bad), "{bad}");
        }
    }
}
