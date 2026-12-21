//! The check of `apps/<id>/`, the `catalog.zeabur.com/v4` apps.
//!
//! `app.yaml` must pass `schema/v4/app.schema.json` and each `locales/<lang>.yaml`
//! `schema/v4/locale.schema.json`. Then the layers must fit: `values` passes the app's
//! `schema.json`, each form path is in both, each locale key names a form path or group, and
//! each target names fields that exist in the objects of a release. The namespaces of the
//! releases must give one scope.
#![expect(
    clippy::disallowed_types,
    reason = "values, the app's schema.json and the objects of a release are JSON of any shape"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;
use zeabur_catalog_format::app::{self, App, Locale, Release, Scope, group_key, path_keys};
use zeabur_catalog_format::check::{StrictProblem, from_yaml};
use zeabur_catalog_format::problem::{
    AppProblem, ComponentProblem, FieldPath, Problem, ProblemKind, Problems, SchemaProblem,
};

use crate::check::{field_path, validator};
use crate::lint::CLUSTER_SCOPED;
use crate::render::documents;

/// The problems of every app under `root`/`apps`, checked against the schemas in `schemas`.
///
/// # Errors
///
/// A directory or a schema of `schemas` cannot be read.
pub(crate) fn problems(root: &Path, schemas: &Path) -> Result<Vec<Problem>, String> {
    let dir = root.join("apps");
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut ids = entries
        .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    ids.sort_unstable();
    let schemas = Schemas {
        app: schema_validator(&schemas.join("app.schema.json"))?,
        locale: schema_validator(&schemas.join("locale.schema.json"))?,
    };
    let mut problems = Vec::new();
    for id in ids {
        problems.extend(app_problems(root, &Path::new("apps").join(id), &schemas));
    }
    Ok(problems)
}

struct Schemas {
    app: jsonschema::Validator,
    locale: jsonschema::Validator,
}

fn schema_validator(path: &Path) -> Result<jsonschema::Validator, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let schema: Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    validator(&schema).map_err(|e| format!("{}: {e}", path.display()))
}

/// The problems of the app in `dir`, relative to `root`: of `app.yaml`, `schema.json`, its
/// locales and the files of its releases.
fn app_problems(root: &Path, dir: &Path, schemas: &Schemas) -> Vec<Problem> {
    let file = dir.join("app.yaml");
    let mut found = Problems::new(&file);
    let Some(app) = read::<App>(root, &file, &schemas.app, &mut found) else {
        return found.into_vec();
    };
    let mut problems = Vec::new();
    let schema = values_schema(root, dir, &app, &mut found, &mut problems);
    form_problems(&app, schema.as_ref(), &mut found);
    problems.extend(locale_problems(root, dir, &app, schemas));
    digest_problems(&app, &mut found);
    let objects = objects(root, dir, &app, &mut problems);
    namespace_problems(&app, &objects, &mut found);
    target_problems(&app, &objects, &mut found);
    problems.splice(0..0, found.into_vec());
    problems
}

/// `path` read strictly, after it passes `schema`; `None` with the problems in `found` when it
/// does not.
fn read<T: zeabur_catalog_format::check::Strict>(
    root: &Path,
    path: &Path,
    schema: &jsonschema::Validator,
    found: &mut Problems,
) -> Option<T> {
    let Ok(text) = fs::read_to_string(root.join(path)) else {
        found.push(FieldPath::root(), AppProblem::Missing);
        return None;
    };
    let instance: Value = match serde_saphyr::from_str(&text) {
        Ok(instance) => instance,
        Err(e) => {
            let message = e.to_string();
            found.push(FieldPath::root(), StrictProblem::Decode { message });
            return None;
        }
    };
    let mut valid = true;
    for error in schema.iter_errors(&instance) {
        let message = error.to_string();
        found.push(field_path(error.instance_path()), SchemaProblem { message });
        valid = false;
    }
    if !valid {
        return None;
    }
    match from_yaml(path, &text) {
        Ok(read) => Some(read),
        Err(problems) => {
            for problem in problems {
                found.push(problem.at, problem.kind);
            }
            None
        }
    }
}

/// The app's `schema.json`, after `values` is checked against it. `None` when it is missing or
/// is no schema, with the problem in `problems`.
fn values_schema(
    root: &Path,
    dir: &Path,
    app: &App,
    found: &mut Problems,
    problems: &mut Vec<Problem>,
) -> Option<SchemaNode> {
    let file = dir.join("schema.json");
    let mut own = Problems::new(&file);
    let schema = app_schema(&root.join(&file), &mut own);
    problems.extend(own.into_vec());
    let (validator, node) = schema?;
    let values = Value::Object(app.values.clone());
    for error in validator.iter_errors(&values) {
        let message = error.to_string();
        let at = FieldPath::root().key("values");
        found.push(
            at.join(field_path(error.instance_path())),
            SchemaProblem { message },
        );
    }
    Some(node)
}

/// The validator of the schema at `path`, and the paths it describes. `None` with the problem
/// in `found` when it is missing or is no schema.
fn app_schema(path: &Path, found: &mut Problems) -> Option<(jsonschema::Validator, SchemaNode)> {
    let Ok(text) = fs::read_to_string(path) else {
        found.push(FieldPath::root(), AppProblem::Missing);
        return None;
    };
    let parsed = serde_json::from_str::<Value>(&text)
        .and_then(|schema| SchemaNode::deserialize(&schema).map(|node| (schema, node)));
    let (schema, node) = match parsed {
        Ok(parsed) => parsed,
        Err(e) => {
            let message = e.to_string();
            found.push(FieldPath::root(), StrictProblem::Decode { message });
            return None;
        }
    };
    if let Err(error) = jsonschema::draft202012::meta::validate(&schema) {
        let message = error.to_string();
        found.push(field_path(error.instance_path()), SchemaProblem { message });
        return None;
    }
    match validator(&schema) {
        Ok(validator) => Some((validator, node)),
        Err(message) => {
            found.push(FieldPath::root(), SchemaProblem { message });
            None
        }
    }
}

/// Each form path is in `values` and in `schema.json`, and each group is in `form.groups`.
fn form_problems(app: &App, schema: Option<&SchemaNode>, found: &mut Problems) {
    let values = Value::Object(app.values.clone());
    let groups: BTreeSet<&str> = app.form.groups.iter().map(|g| g.name.as_str()).collect();
    for (i, field) in app.form.fields.iter().enumerate() {
        let at = FieldPath::root().key("form").key("fields").index(i);
        let keys = path_keys(&field.path);
        if walk(&values, &keys).is_none() {
            found.push(at.clone().key("path"), AppProblem::NotInValues);
        }
        if schema.is_some_and(|schema| !schema.covers(&keys)) {
            found.push(at.clone().key("path"), AppProblem::NotInSchema);
        }
        if let Some(group) = &field.group
            && !groups.contains(group.as_str())
        {
            found.push(at.key("group"), AppProblem::NoGroup);
        }
    }
}

/// Each `locales/<lang>.yaml` passes its schema, and each of its keys names a form path or
/// group.
fn locale_problems(root: &Path, dir: &Path, app: &App, schemas: &Schemas) -> Vec<Problem> {
    let keys: BTreeSet<String> = app
        .form
        .fields
        .iter()
        .map(|f| f.path.clone())
        .chain(app.form.groups.iter().map(|g| group_key(&g.name)))
        .collect();
    let locales = dir.join("locales");
    let Ok(entries) = fs::read_dir(root.join(&locales)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| locales.join(entry.file_name()))
        .collect();
    files.sort_unstable();
    let mut problems = Vec::new();
    for file in files {
        let mut found = Problems::new(&file);
        if let Some(locale) = read::<Locale>(root, &file, &schemas.locale, &mut found) {
            for key in locale.keys().filter(|key| !keys.contains(*key)) {
                found.push(
                    FieldPath::root().key(key.as_str()),
                    AppProblem::UnknownLocaleKey,
                );
            }
        }
        problems.extend(found.into_vec());
    }
    problems
}

/// A `manifest` release with `urls` has one digest for each URL.
fn digest_problems(app: &App, found: &mut Problems) {
    for (i, release) in app.releases.iter().enumerate() {
        if let Release::Manifest(r) = release
            && r.url_digests.len() != r.urls.len()
        {
            let at = FieldPath::root().key("releases").index(i).key("urlDigests");
            found.push(at, ComponentProblem::UrlDigests { urls: r.urls.len() });
        }
    }
}

/// An object of a release.
struct Object {
    /// The index of its release in `releases`.
    release: usize,
    /// Its `kind` and `metadata.name`.
    head: Head,
    /// The object as written.
    value: Value,
}

impl Object {
    /// `<kind>/<name>`.
    fn id(&self) -> String {
        format!("{}/{}", self.head.kind, self.head.metadata.name)
    }
}

#[derive(Debug, Default, Deserialize)]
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
}

fn problem(file: PathBuf, at: FieldPath, kind: impl Into<ProblemKind>) -> Problem {
    Problem {
        file,
        at,
        kind: kind.into(),
    }
}

/// The objects of the releases whose files are in the app: an `inline` release, and a
/// `manifest` release with `file`. A `helm` release and a `manifest` release with `urls` are
/// rendered or downloaded only at install.
fn objects(root: &Path, dir: &Path, app: &App, problems: &mut Vec<Problem>) -> Vec<Object> {
    let mut objects = Vec::new();
    for (i, release) in app.releases.iter().enumerate() {
        let (text, file, at) = match release {
            Release::Inline(r) => (
                r.manifests.clone().into_bytes(),
                dir.join("app.yaml"),
                FieldPath::root().key("releases").index(i).key("manifests"),
            ),
            Release::Manifest(app::ManifestRelease {
                file: Some(name), ..
            }) => {
                let file = dir.join(name);
                let Ok(text) = fs::read(root.join(&file)) else {
                    problems.push(problem(file, FieldPath::root(), AppProblem::Missing));
                    continue;
                };
                (text, file, FieldPath::root())
            }
            Release::Helm(_) | Release::Manifest(_) | Release::Unknown => continue,
        };
        match documents(&text) {
            Ok(docs) => objects.extend(docs.into_iter().map(|value| Object {
                release: i,
                head: Head::deserialize(&value).unwrap_or_default(),
                value,
            })),
            Err(message) => problems.push(problem(file, at, AppProblem::Objects { message })),
        }
    }
    objects
}

/// Every release names a namespace or none does. Without one, the app has one release and no
/// cluster-scoped object. With them, each key of `values` names a chart release.
fn namespace_problems(app: &App, objects: &[Object], found: &mut Problems) {
    let releases = FieldPath::root().key("releases");
    match app.scope() {
        None => found.push(releases, AppProblem::MixedNamespaces),
        Some(Scope::Project) => {
            if app.releases.len() > 1 {
                found.push(releases.clone(), AppProblem::ManyReleases);
            }
            for object in objects {
                if CLUSTER_SCOPED.contains(&object.head.kind.as_str()) {
                    let at = releases.clone().index(object.release);
                    found.push(
                        at,
                        AppProblem::ClusterScoped {
                            object: object.id(),
                        },
                    );
                }
            }
        }
        Some(Scope::Cluster) => {
            for key in app.values.keys() {
                if !matches!(app.release(key), Some(Release::Helm(_))) {
                    let at = FieldPath::root().key("values").key(key.as_str());
                    found.push(at, AppProblem::NotAChartRelease);
                }
            }
        }
    }
}

/// Each target's `select` matches an object of a release, and each of its field paths exists in
/// every object it matches, selecting the items of a named list by name.
fn target_problems(app: &App, objects: &[Object], found: &mut Problems) {
    for (path, targets) in &app.targets {
        for (i, target) in targets.iter().enumerate() {
            let at = FieldPath::root().key("targets").key(path.as_str()).index(i);
            let matched: Vec<&Object> = objects
                .iter()
                .filter(|o| {
                    o.head.kind == target.select.kind && o.head.metadata.name == target.select.name
                })
                .collect();
            if matched.is_empty() {
                found.push(at.clone().key("select"), AppProblem::NoObject);
            }
            for (j, field_path) in target.field_paths.iter().enumerate() {
                let keys = path_keys(field_path);
                let at = at.clone().key("fieldPaths").index(j);
                for object in &matched {
                    let kind = match walk(&object.value, &keys) {
                        None => AppProblem::NoField {
                            object: object.id(),
                        },
                        Some(Walked { by_position: true }) => AppProblem::ByPosition {
                            object: object.id(),
                        },
                        Some(Walked { by_position: false }) => continue,
                    };
                    found.push(at.clone(), kind);
                }
            }
        }
    }
}

/// A path that exists.
struct Walked {
    /// It selects an item of a named list by position.
    by_position: bool,
}

/// Follows `keys` into `value`: a key into a mapping, `[<key>=<value>]` into the item of a list
/// whose `<key>` is `<value>`, and a number into the item of a list at that position. A list is
/// named when each of its items has a `name`. `None` when the path does not exist.
fn walk(value: &Value, keys: &[String]) -> Option<Walked> {
    let mut node = value;
    let mut by_position = false;
    for key in keys {
        node = match node {
            Value::Object(map) => map.get(key)?,
            Value::Array(items) => {
                if let Some((field, want)) = key
                    .strip_prefix('[')
                    .and_then(|k| k.strip_suffix(']'))
                    .and_then(|k| k.split_once('='))
                {
                    items.iter().find(|item| {
                        item.as_object()
                            .and_then(|m| m.get(field))
                            .and_then(Value::as_str)
                            == Some(want)
                    })?
                } else {
                    let named = items
                        .iter()
                        .all(|item| item.as_object().is_some_and(|m| m.contains_key("name")));
                    by_position |= named;
                    items.get(key.parse::<usize>().ok()?)?
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => return None,
        };
    }
    Some(Walked { by_position })
}

/// The parts of a JSON Schema (2020-12) that say which paths it describes.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SchemaNode {
    #[serde(default, rename = "$ref")]
    reference: Option<String>,
    #[serde(default, rename = "$defs")]
    defs: BTreeMap<String, Subschema>,
    #[serde(default)]
    properties: BTreeMap<String, Subschema>,
    #[serde(default)]
    additional_properties: Option<Subschema>,
    #[serde(default)]
    prefix_items: Vec<Subschema>,
    #[serde(default)]
    items: Option<Subschema>,
    #[serde(default)]
    all_of: Vec<Subschema>,
    #[serde(default)]
    any_of: Vec<Subschema>,
    #[serde(default)]
    one_of: Vec<Subschema>,
}

/// A schema, or `true` or `false`.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Subschema {
    Bool(bool),
    Node(Box<SchemaNode>),
}

/// How deep a path may go through `$ref`s and subschemas, which ends a cycle.
const MAX_DEPTH: usize = 64;

impl SchemaNode {
    /// Whether the schema describes the value at `keys`: each key is a property, a position in
    /// `prefixItems` or `items`, or falls under an `additionalProperties` schema, of the schema
    /// or of a schema it applies too: a local `$ref` to `#/$defs/<name>`, or one of its `allOf`,
    /// `anyOf` or `oneOf` subschemas.
    fn covers(&self, keys: &[String]) -> bool {
        self.covers_at(self, keys, 0)
    }

    fn covers_at(&self, node: &Self, keys: &[String], depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let Some((key, rest)) = keys.split_first() else {
            return true;
        };
        let referenced = node.reference.as_deref().and_then(|r| self.definition(r));
        let composed = node.all_of.iter().chain(&node.any_of).chain(&node.one_of);
        let applied = referenced
            .into_iter()
            .chain(composed.filter_map(|sub| match sub {
                Subschema::Node(sub) => Some(sub.as_ref()),
                Subschema::Bool(_) => None,
            }));
        if applied
            .into_iter()
            .any(|sub| self.covers_at(sub, keys, depth + 1))
        {
            return true;
        }
        let position = key.parse::<usize>().ok();
        let next = node
            .properties
            .get(key)
            .or_else(|| position.and_then(|p| node.prefix_items.get(p)))
            .or_else(|| position.and(node.items.as_ref()))
            .or(node.additional_properties.as_ref());
        match next {
            Some(Subschema::Node(next)) => self.covers_at(next, rest, depth + 1),
            Some(Subschema::Bool(true)) => rest.is_empty(),
            Some(Subschema::Bool(false)) | None => false,
        }
    }

    /// The schema that `reference`, `#/$defs/<name>`, names.
    fn definition(&self, reference: &str) -> Option<&Self> {
        match self.defs.get(reference.strip_prefix("#/$defs/")?)? {
            Subschema::Node(node) => Some(node),
            Subschema::Bool(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
    }

    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &to.join(entry.file_name()));
            } else {
                fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
            }
        }
    }

    /// The problems of the fixture app `id`, with `from` replaced by `to` in its file `file`.
    fn problems_with(id: &str, file: &str, from: &str, to: &str) -> Vec<Problem> {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("apps").join(id);
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/apps")
                .join(id),
            &dir,
        );
        let path = dir.join(file);
        let text = fs::read_to_string(&path).unwrap_or_default();
        assert!(text.contains(from), "{file} has no {from:?}");
        fs::write(&path, text.replacen(from, to, 1)).unwrap();
        problems(root.path(), &repo().join("schema/v4")).unwrap()
    }

    fn file(id: &str, name: &str) -> PathBuf {
        Path::new("apps").join(id).join(name)
    }

    fn found(id: &str, name: &str, at: FieldPath, kind: AppProblem) -> Problem {
        problem(file(id, name), at, kind)
    }

    fn fields(i: usize) -> FieldPath {
        FieldPath::root().key("form").key("fields").index(i)
    }

    fn target(value: &str, i: usize) -> FieldPath {
        FieldPath::root().key("targets").key(value).index(i)
    }

    #[test]
    fn a_component_like_app_passes() {
        assert_eq!(problems_with("proxy", "app.yaml", "", ""), []);
    }

    #[test]
    fn a_template_like_app_passes() {
        assert_eq!(problems_with("notes", "app.yaml", "", ""), []);
    }

    #[test]
    fn a_form_path_is_in_values() {
        let found_problems = problems_with("notes", "app.yaml", "ownerEmail: \"\"", "");
        let at = fields(2).key("path");
        assert!(found_problems.contains(&found("notes", "app.yaml", at, AppProblem::NotInValues)));
    }

    #[test]
    fn a_form_path_is_in_the_schema() {
        let found_problems = problems_with("proxy", "schema.json", "\"replicas\"", "\"count\"");
        let at = fields(0).key("path");
        assert!(found_problems.contains(&found("proxy", "app.yaml", at, AppProblem::NotInSchema)));
    }

    #[test]
    fn a_form_group_is_in_the_groups() {
        let found_problems =
            problems_with("proxy", "app.yaml", "[{name: scaling}]", "[{name: size}]");
        let at = fields(0).key("group");
        assert!(found_problems.contains(&found("proxy", "app.yaml", at, AppProblem::NoGroup)));
    }

    #[test]
    fn a_form_path_may_be_in_a_composed_schema() {
        let found_problems = problems_with(
            "proxy",
            "schema.json",
            r##""deployment": {"$ref": "#/$defs/deployment"}"##,
            r##""deployment": {"allOf": [{"$ref": "#/$defs/deployment"}]}"##,
        );
        assert_eq!(found_problems, []);
    }

    #[test]
    fn a_manifest_release_has_a_digest_per_url() {
        let found_problems = problems_with(
            "notes",
            "app.yaml",
            "  - {name: notes, type: manifest, file: manifests.yaml}",
            "  - {name: notes, type: manifest, urls: [\"https://example.com/{version}.yaml\"], \
             version: \"1\", urlDigests: []}",
        );
        let at = FieldPath::root().key("releases").index(0).key("urlDigests");
        let kind = ComponentProblem::UrlDigests { urls: 1 };
        assert!(found_problems.contains(&problem(file("notes", "app.yaml"), at, kind)));
    }

    #[test]
    fn a_form_path_may_be_beside_a_ref() {
        let found_problems = problems_with(
            "proxy",
            "schema.json",
            r#"      "type": "object",
      "properties": {
        "kind""#,
            r##"      "$ref": "#/$defs/object",
      "properties": {
        "kind""##,
        );
        assert_eq!(found_problems, []);
    }

    #[test]
    fn the_values_pass_the_schema() {
        let found_problems = problems_with("proxy", "app.yaml", "replicas: 1", "replicas: 0");
        let at = FieldPath::root()
            .key("values")
            .key("proxy")
            .key("deployment")
            .key("replicas");
        assert!(
            found_problems
                .iter()
                .any(|p| p.file == file("proxy", "app.yaml")
                    && p.at == at
                    && matches!(p.kind, ProblemKind::Schema(_)))
        );
    }

    #[test]
    fn an_app_has_a_schema() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("apps/notes");
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/apps/notes"),
            &dir,
        );
        fs::remove_file(dir.join("schema.json")).unwrap();
        let found_problems = problems(root.path(), &repo().join("schema/v4")).unwrap();
        let missing = found(
            "notes",
            "schema.json",
            FieldPath::root(),
            AppProblem::Missing,
        );
        assert!(found_problems.contains(&missing));
    }

    #[test]
    fn a_locale_key_is_a_form_path_or_group() {
        let found_problems = problems_with("notes", "locales/zh-TW.yaml", "domain:", "domian:");
        let at = FieldPath::root().key("domian");
        let kind = AppProblem::UnknownLocaleKey;
        assert!(found_problems.contains(&found("notes", "locales/zh-TW.yaml", at, kind)));
    }

    #[test]
    fn a_target_matches_an_object() {
        let found_problems = problems_with(
            "notes",
            "app.yaml",
            "{kind: Deployment, name: notes}",
            "{kind: Deployment, name: note}",
        );
        let at = target("domain", 1).key("select");
        assert!(found_problems.contains(&found("notes", "app.yaml", at, AppProblem::NoObject)));
    }

    #[test]
    fn a_field_path_exists_in_the_object() {
        let found_problems =
            problems_with("notes", "app.yaml", "spec.tls.0.hosts.0", "spec.tls.0.host");
        let at = target("domain", 0).key("fieldPaths").index(1);
        let object = "Ingress/notes".to_owned();
        let kind = AppProblem::NoField { object };
        assert!(found_problems.contains(&found("notes", "app.yaml", at, kind)));
    }

    #[test]
    fn a_field_path_selects_a_named_item_by_name() {
        let found_problems = problems_with(
            "notes",
            "app.yaml",
            "containers.[name=notes]",
            "containers.0",
        );
        let at = target("domain", 1).key("fieldPaths").index(0);
        let object = "Deployment/notes".to_owned();
        let kind = AppProblem::ByPosition { object };
        assert!(found_problems.contains(&found("notes", "app.yaml", at, kind)));
    }

    #[test]
    fn every_release_names_a_namespace_or_none_does() {
        let found_problems = problems_with("proxy", "app.yaml", "    namespace: proxy\n", "");
        let at = FieldPath::root().key("releases");
        let kind = AppProblem::MixedNamespaces;
        assert!(found_problems.contains(&found("proxy", "app.yaml", at, kind)));
    }

    #[test]
    fn an_app_without_a_namespace_has_one_release() {
        let found_problems = problems_with(
            "notes",
            "app.yaml",
            "file: manifests.yaml}",
            "file: manifests.yaml}\n  - {name: more, type: inline, manifests: \"\"}",
        );
        let at = FieldPath::root().key("releases");
        let kind = AppProblem::ManyReleases;
        assert!(found_problems.contains(&found("notes", "app.yaml", at, kind)));
    }

    #[test]
    fn an_app_without_a_namespace_holds_no_cluster_scoped_object() {
        let found_problems = problems_with(
            "notes",
            "manifests.yaml",
            "---\n",
            "---\napiVersion: rbac.authorization.k8s.io/v1\nkind: ClusterRole\nmetadata: {name: \
             notes}\n---\n",
        );
        let at = FieldPath::root().key("releases").index(0);
        let object = "ClusterRole/notes".to_owned();
        let kind = AppProblem::ClusterScoped { object };
        assert!(found_problems.contains(&found("notes", "app.yaml", at, kind)));
    }

    #[test]
    fn a_values_key_of_an_app_with_namespaces_names_a_chart_release() {
        let found_problems = problems_with(
            "proxy",
            "app.yaml",
            "values:\n",
            "values:\n  proxy-crds: {}\n",
        );
        let at = FieldPath::root().key("values").key("proxy-crds");
        let kind = AppProblem::NotAChartRelease;
        assert!(found_problems.contains(&found("proxy", "app.yaml", at, kind)));
    }

    #[test]
    fn a_problem_names_the_file_and_the_path() {
        let at = target("domain", 0).key("fieldPaths").index(1);
        let object = "Ingress/notes".to_owned();
        let problem = found("notes", "app.yaml", at, AppProblem::NoField { object });
        assert_eq!(
            problem.to_string(),
            "apps/notes/app.yaml: targets.domain[0].fieldPaths[1]: Ingress/notes has no such field"
        );
    }
}
