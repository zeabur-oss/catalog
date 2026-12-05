//! The check of a chart release's values against the `values.schema.json` of its chart, the
//! schema that the API publishes for installers.
#![expect(
    clippy::disallowed_types,
    reason = "a chart's values and its schema are JSON of any shape"
)]

use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;
use zeabur_catalog_format::component::HelmRelease;
use zeabur_catalog_format::problem::RenderProblem;
use zeabur_catalog_format::values::Values;

use super::{Cache, chart_root};
use crate::check::field_path;

/// The file of a chart that holds the JSON Schema of its values.
pub(crate) const FILE: &str = "values.schema.json";

/// What the `values.schema.json` of the chart of `release` finds in `values`, the values that
/// the release installs with. Nothing when the chart has no such file.
pub(crate) fn check(cache: &Cache, release: &HelmRelease, values: Values) -> Vec<RenderProblem> {
    let files = cache.chart_file(release, FILE).and_then(|schema| {
        let Some(schema) = schema else {
            return Ok(None);
        };
        let chart = Chart::read(&cache.unpacked(release)?)?;
        Ok(Some((schema, chart)))
    });
    match files {
        Ok(Some((schema, chart))) => problems(&release.name, &schema, &chart, values),
        Ok(None) => Vec::new(),
        Err(message) => vec![RenderProblem::ValuesSchema {
            release: release.name.clone(),
            message,
        }],
    }
}

/// A chart as Helm coalesces its values: its `values.yaml`, the dependencies of its
/// `Chart.yaml`, and the charts in its `charts/` directory.
#[derive(Debug, Clone, Default)]
struct Chart {
    /// The name the parent's values hold the chart's values under: its alias, else its name.
    name: String,
    defaults: Values,
    dependencies: Vec<Dependency>,
    subcharts: Vec<Self>,
}

/// The part of a `Chart.yaml` that decides the values.
#[derive(Deserialize)]
struct Metadata {
    name: String,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

/// A dependency of a `Chart.yaml`.
#[derive(Debug, Clone, Default, Deserialize)]
struct Dependency {
    name: String,
    #[serde(default)]
    alias: Option<String>,
    /// Comma-separated paths of values; the first that holds a boolean turns the chart on or off.
    #[serde(default)]
    condition: Option<String>,
    /// Names under the `tags` value; the chart is off when one is `false` and none is `true`.
    #[serde(default)]
    tags: Vec<String>,
    /// Values of the chart that the parent takes into its own values.
    #[serde(default, rename = "import-values")]
    import_values: Vec<Import>,
}

/// An entry of a dependency's `import-values`.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Import {
    /// The mapping `exports.<name>` of the chart's values, taken into the top of the parent's.
    Exports(String),
    /// The mapping at the dotted path `child` of the chart's values, taken into the parent's at
    /// the dotted path `parent`, or at the top for `.`.
    Path { child: String, parent: String },
}

impl Chart {
    /// The chart in the directory `dir`, with the subcharts in its `charts/` directory: a
    /// directory, or a `.tgz` that [`Cache::unpacked`] unpacked into `<file>.d`.
    fn read(dir: &Path) -> Result<Self, String> {
        let path = dir.join("Chart.yaml");
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let meta: Metadata =
            serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let path = dir.join("values.yaml");
        let defaults = match fs::read(&path) {
            Ok(bytes) => serde_saphyr::from_str::<Option<Values>>(&String::from_utf8_lossy(&bytes))
                .map_err(|e| format!("values.yaml of the chart {}: {e}", meta.name))?
                .unwrap_or_default(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Values::new(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let mut subcharts = Vec::new();
        let charts = dir.join("charts");
        if let Ok(entries) = fs::read_dir(&charts) {
            let mut paths = entries
                .map(|e| e.map(|e| e.path()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("{}: {e}", charts.display()))?;
            paths.sort();
            for path in paths {
                if path.join("Chart.yaml").is_file() {
                    subcharts.push(Self::read(&path)?);
                } else if path.extension().is_some_and(|x| x == "d") && path.is_dir() {
                    subcharts.push(Self::read(&chart_root(&path)?)?);
                }
            }
        }
        Ok(Self {
            name: meta.name,
            defaults,
            dependencies: meta.dependencies,
            subcharts,
        })
    }

    /// The chart with each dependency named by its alias, as Helm loads it: a subchart that
    /// no dependency names stays, and a dependency without a subchart is left out.
    fn aliased(&self) -> Self {
        let named = |sub: &Self| self.dependencies.iter().any(|d| d.name == sub.name);
        let mut subcharts: Vec<Self> = self
            .subcharts
            .iter()
            .filter(|s| !named(s))
            .cloned()
            .collect();
        let mut dependencies = Vec::new();
        for dependency in &self.dependencies {
            let Some(sub) = self.subcharts.iter().find(|s| s.name == dependency.name) else {
                continue;
            };
            let name = dependency.alias.clone().unwrap_or_else(|| sub.name.clone());
            subcharts.push(Self {
                name: name.clone(),
                ..sub.clone()
            });
            dependencies.push(Dependency {
                name,
                ..dependency.clone()
            });
        }
        Self {
            subcharts: subcharts.iter().map(Self::aliased).collect(),
            dependencies,
            ..self.clone()
        }
    }

    /// The chart without the subcharts whose condition or tags `values` turn off, read at
    /// `path`, the keys of the chart's values in `values`.
    fn enabled(&self, values: &Values, path: &str) -> Self {
        let off = |sub: &Self| {
            self.dependencies
                .iter()
                .find(|d| d.name == sub.name)
                .is_some_and(|d| !d.enabled(values, path))
        };
        let subcharts = self
            .subcharts
            .iter()
            .filter(|s| !off(s))
            .map(|s| s.enabled(values, &format!("{path}{}.", s.name)))
            .collect();
        Self {
            subcharts,
            ..self.clone()
        }
    }

    /// The values that the chart installs with, as Helm's `CoalesceValues` builds them before
    /// it checks the schema: `values` over the chart's defaults, and under the key of each
    /// subchart that is on, the subchart's values over its defaults, with the parent's
    /// `global` over the subchart's.
    fn install_values(&self, values: Values) -> Values {
        let all = self.aliased();
        let mut probe = values.clone();
        all.coalesce(&mut probe);
        let mut values = values;
        all.enabled(&probe, "").imported().coalesce(&mut values);
        values
    }

    /// The chart with the `import-values` of its dependencies in its defaults, as Helm's
    /// `processDependencyImportValues` in merge mode does it at install: the subcharts first,
    /// then the chart, whose own values win over what it imports.
    fn imported(&self) -> Self {
        let subcharts: Vec<Self> = self.subcharts.iter().map(Self::imported).collect();
        let chart = Self {
            subcharts,
            ..self.clone()
        };
        if chart
            .dependencies
            .iter()
            .all(|d| d.import_values.is_empty())
        {
            return chart;
        }
        let mut own = chart.defaults.clone();
        chart.coalesce(&mut own);
        let mut taken = Values::new();
        for dependency in &chart.dependencies {
            for import in &dependency.import_values {
                let (child, parent) = match import {
                    Import::Exports(name) => (format!("exports.{name}"), "."),
                    Import::Path { child, parent } => (child.clone(), parent.as_str()),
                };
                // Helm skips an import whose source is no mapping.
                let Some(Value::Object(table)) =
                    lookup(&own, &format!("{}.{child}", dependency.name))
                else {
                    continue;
                };
                under(&mut taken, &at_path(parent, table.clone()), true);
            }
        }
        under(&mut own, &taken, true);
        Self {
            defaults: own,
            ..chart
        }
    }

    /// Fills in `values` from the chart's defaults and those of its subcharts.
    fn coalesce(&self, values: &mut Values) {
        // Helm keeps a `null` under the key of a subchart until it coalesces that subchart, so
        // that the subchart's own default goes too.
        let subchart = |key: &str| self.subcharts.iter().any(|s| s.name == key);
        for (key, default) in &self.defaults {
            match (values.get_mut(key), default) {
                (None, _) => {
                    values.insert(key.clone(), default.clone());
                }
                (Some(Value::Null), _) => {
                    values.remove(key);
                }
                (Some(Value::Object(values)), Value::Object(defaults)) => {
                    under(values, defaults, subchart(key));
                }
                (Some(_), _) => {}
            }
        }
        let global = match values.get("global") {
            Some(Value::Object(global)) => global.clone(),
            _ => Values::new(),
        };
        for sub in &self.subcharts {
            let entry = values
                .entry(sub.name.clone())
                .or_insert_with(|| Value::Object(Values::new()));
            // Helm refuses a subchart whose values are no mapping.
            let Value::Object(own) = entry else {
                continue;
            };
            over_global(own, global.clone());
            sub.coalesce(own);
        }
    }
}

impl Dependency {
    /// Whether the chart is on, as Helm decides it: by the first path of its condition that
    /// holds a boolean, else by its tags, else on.
    fn enabled(&self, values: &Values, path: &str) -> bool {
        let condition = self.condition.as_deref().unwrap_or_default();
        let by_condition = condition
            .split(',')
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .find_map(|c| lookup(values, &format!("{path}{c}")).and_then(Value::as_bool));
        if let Some(on) = by_condition {
            return on;
        }
        let tags = values.get("tags").and_then(Value::as_object);
        let tag = |want: bool| {
            self.tags
                .iter()
                .any(|t| tags.and_then(|tags| tags.get(t)).and_then(Value::as_bool) == Some(want))
        };
        tag(true) || !tag(false)
    }
}

/// The value at the dotted `path` in `values`.
fn lookup<'a>(values: &'a Values, path: &str) -> Option<&'a Value> {
    let mut keys = path.split('.');
    let mut value = values.get(keys.next()?)?;
    for key in keys {
        value = value.as_object()?.get(key)?;
    }
    Some(value)
}

/// Fills in `values` from `defaults` as Helm's `coalesceTablesFullKey` does: a key that
/// `values` lacks takes the default, and a mapping in both fills in key by key. A `null` over a
/// default removes the key, or stays when `keep_null` (Helm's merge mode).
fn under(values: &mut Values, defaults: &Values, keep_null: bool) {
    for (key, default) in defaults {
        match (values.get_mut(key), default) {
            (None, _) => {
                values.insert(key.clone(), default.clone());
            }
            (Some(Value::Null), _) if !keep_null => {
                values.remove(key);
            }
            (Some(Value::Object(values)), Value::Object(defaults)) => {
                under(values, defaults, keep_null);
            }
            (Some(_), _) => {}
        }
    }
}

/// `table` at the dotted `path`, as nested mappings; `table` itself for `.`.
fn at_path(path: &str, table: Values) -> Values {
    if path == "." {
        return table;
    }
    path.rsplit('.').fold(table, |inner, key| {
        let mut outer = Values::new();
        outer.insert(key.to_owned(), Value::Object(inner));
        outer
    })
}

/// Puts the parent's `global` over the `global` of a subchart's `values`, as Helm passes
/// globals down: a mapping in both fills in from the subchart's, anything else replaces.
fn over_global(values: &mut Values, parent: Values) {
    let entry = values
        .entry("global".to_owned())
        .or_insert_with(|| Value::Object(Values::new()));
    let Value::Object(own) = entry else {
        return;
    };
    for (key, value) in parent {
        match (own.get(&key), value) {
            (Some(Value::Object(theirs)), Value::Object(mut ours)) => {
                under(&mut ours, theirs, false);
                own.insert(key, Value::Object(ours));
            }
            (Some(Value::Object(_)), _) => {}
            (_, value) => {
                own.insert(key, value);
            }
        }
    }
}

/// What `schema` finds in the values that `chart` installs with when a person sets `values`,
/// as Helm validates them. The draft is the one that the schema's `$schema` names, and 2020-12
/// without one.
fn problems(release: &str, schema: &[u8], chart: &Chart, values: Values) -> Vec<RenderProblem> {
    let failed = |message: String| {
        vec![RenderProblem::ValuesSchema {
            release: release.to_owned(),
            message,
        }]
    };
    let schema: Value = match serde_json::from_slice(schema) {
        Ok(schema) => schema,
        Err(e) => return failed(e.to_string()),
    };
    let validator = match jsonschema::options().build(&schema) {
        Ok(validator) => validator,
        Err(e) => return failed(e.to_string()),
    };
    let merged = Value::Object(chart.install_values(values));
    validator
        .iter_errors(&merged)
        .map(|error| RenderProblem::ChartValues {
            release: release.to_owned(),
            value: field_path(error.instance_path()),
            message: error.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_catalog_format::problem::FieldPath;

    use super::*;

    fn values(value: Value) -> Values {
        let Value::Object(map) = value else {
            unreachable!()
        };
        map
    }

    /// A chart without subcharts whose `values.yaml` is `defaults`.
    fn chart(defaults: &[u8]) -> Chart {
        let defaults = serde_saphyr::from_str::<Option<Values>>(&String::from_utf8_lossy(defaults));
        Chart {
            name: "app".to_owned(),
            defaults: defaults.unwrap().unwrap_or_default(),
            ..Chart::default()
        }
    }

    fn paths(found: &[RenderProblem]) -> Vec<String> {
        found
            .iter()
            .map(|p| {
                let RenderProblem::ChartValues { value, .. } = p else {
                    panic!("{p:?}")
                };
                value.to_string()
            })
            .collect()
    }

    const DRAFT7: &str = r#"{
        "$schema": "http://json-schema.org/draft-07/schema#",
        "type": "object",
        "required": ["image"],
        "properties": {
            "image": {"type": "object", "properties": {"tag": {"type": "string"}}},
            "replicas": {"type": "integer", "minimum": 1}
        }
    }"#;

    /// The chart's `values.yaml` gives `image`, which the schema requires.
    #[test]
    fn values_pass_over_the_chart_defaults() {
        let defaults = b"image:\n  tag: v1\nreplicas: 1\n";
        let found = problems(
            "app",
            DRAFT7.as_bytes(),
            &chart(defaults),
            values(json!({"replicas": 2})),
        );
        assert_eq!(found, []);
    }

    #[test]
    fn a_value_the_schema_refuses_names_its_path() {
        let defaults = b"image:\n  tag: v1\n";
        let set = values(json!({"replicas": 0, "image": {"tag": 3}}));
        let found = problems("app", DRAFT7.as_bytes(), &chart(defaults), set);
        let mut found = paths(&found);
        found.sort();
        assert_eq!(found, ["image.tag", "replicas"]);
    }

    /// `null` removes a chart value, as with Helm.
    #[test]
    fn null_removes_a_chart_value() {
        let defaults = b"image:\n  tag: v1\n";
        let found = problems(
            "app",
            DRAFT7.as_bytes(),
            &chart(defaults),
            values(json!({"image": null})),
        );
        assert_eq!(paths(&found), [""]);
        assert_eq!(
            found.first().map(|p| matches!(p, RenderProblem::ChartValues { value, .. } if *value == FieldPath::root())),
            Some(true)
        );
    }

    /// Draft 7 ignores the keywords beside a `$ref`; 2020-12, the draft of a schema without
    /// `$schema`, applies them.
    #[test]
    fn the_schema_is_read_in_the_draft_it_declares() {
        let schema = r##"{"definitions": {"any": {}},
            "properties": {"tag": {"$ref": "#/definitions/any", "type": "string"}}}"##;
        let declared = schema.replacen(
            '{',
            r#"{"$schema": "http://json-schema.org/draft-07/schema#", "#,
            1,
        );
        let set = values(json!({"tag": 1}));
        assert_eq!(
            problems("app", declared.as_bytes(), &chart(b""), set.clone()),
            []
        );
        assert_eq!(
            paths(&problems("app", schema.as_bytes(), &chart(b""), set)),
            ["tag"]
        );
    }

    #[test]
    fn a_schema_that_is_no_json_or_names_another_file_is_a_problem() {
        let remote = br#"{"$ref": "https://example.com/values.schema.json"}"#;
        for schema in [&b"{"[..], remote] {
            let found = problems("app", schema, &chart(b""), Values::new());
            assert!(
                matches!(found.as_slice(), [RenderProblem::ValuesSchema { release, .. }] if release == "app"),
                "{found:?}"
            );
        }
    }

    #[test]
    fn an_empty_values_yaml_gives_no_defaults() {
        let schema = br#"{"type": "object", "properties": {"a": {"type": "integer"}}}"#;
        assert_eq!(
            problems("app", schema, &chart(b"# none\n"), values(json!({"a": 1}))),
            []
        );
    }

    /// Writes the chart `name` with `files` into `dir` and packs it into `<name>-1.0.0.tgz`
    /// there, as `helm package` does.
    fn package(dir: &Path, name: &str, files: &[(&str, &[u8])]) -> std::path::PathBuf {
        let root = dir.join(name);
        for (file, data) in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        let tgz = dir.join(format!("{name}-1.0.0.tgz"));
        let status = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&tgz)
            .arg("-C")
            .arg(dir)
            .arg(name)
            .status()
            .unwrap();
        assert!(status.success());
        tgz
    }

    const NEEDS_PORT: &str = r#"{"type": "object", "required": ["child"],
        "properties": {"child": {"type": "object", "required": ["port"],
            "properties": {"port": {"type": "integer"}}}}}"#;

    /// The parent's schema requires `child.port`, which only the `values.yaml` of its packed
    /// subchart `child` gives, as Helm coalesces it before it checks the schema.
    #[test]
    fn a_subchart_gives_a_value_the_parent_schema_requires() {
        let root = std::env::temp_dir().join(format!(
            "zeabur-catalog-values-schema-{}-subchart",
            std::process::id()
        ));
        fs::remove_dir_all(&root).unwrap_or_default();
        let child = package(
            &root.join("child"),
            "child",
            &[
                (
                    "Chart.yaml",
                    b"apiVersion: v2\nname: child\nversion: 1.0.0\n",
                ),
                ("values.yaml", b"port: 80\n"),
            ],
        );
        let chart = package(
            &root.join("parent"),
            "parent",
            &[
                (
                    "Chart.yaml",
                    b"apiVersion: v2\nname: parent\nversion: 1.0.0\n\
                      dependencies:\n  - name: child\n    version: 1.0.0\n",
                ),
                ("values.yaml", b"child: {}\n"),
                ("values.schema.json", NEEDS_PORT.as_bytes()),
                ("charts/child-1.0.0.tgz", &fs::read(&child).unwrap()),
            ],
        );
        let release: HelmRelease = serde_json::from_value(json!({
            "name": "parent", "namespace": "app", "chart": "parent",
            "repo": "https://charts.example.com", "version": "1.0.0", "chartDigest": "",
        }))
        .unwrap();
        let cache = Cache::at(root.join("cache"), false);
        let dir = cache.chart_dir(&release);
        fs::create_dir_all(&dir).unwrap();
        fs::copy(&chart, dir.join("parent-1.0.0.tgz")).unwrap();
        let found = check(&cache, &release, Values::new());
        let refused = check(
            &cache,
            &release,
            values(json!({"child": {"port": "eighty"}})),
        );
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, []);
        assert_eq!(paths(&refused), ["child.port"]);
    }

    /// A chart `parent` whose dependency `child` has `port: 80` in its `values.yaml`.
    fn parent(dependency: Dependency) -> Chart {
        Chart {
            name: "parent".to_owned(),
            defaults: values(json!({"global": {"region": "eu"}})),
            dependencies: vec![dependency],
            subcharts: vec![Chart {
                name: "child".to_owned(),
                defaults: values(json!({"port": 80, "global": {"region": "us", "zone": "a"}})),
                ..Chart::default()
            }],
        }
    }

    #[test]
    fn subchart_defaults_go_under_the_alias_with_the_parent_globals() {
        let chart = parent(Dependency {
            name: "child".to_owned(),
            alias: Some("web".to_owned()),
            ..Dependency::default()
        });
        let got = chart.install_values(values(json!({"web": {"port": 81}})));
        assert_eq!(
            Value::Object(got),
            json!({
                "global": {"region": "eu"},
                "web": {"port": 81, "global": {"region": "eu", "zone": "a"}},
            })
        );
    }

    /// A condition that holds a boolean decides over the tags; without one, a tag that is
    /// `false` turns the subchart off unless another is `true`.
    #[test]
    fn a_condition_or_tags_turn_a_subchart_off() {
        let dependency = Dependency {
            name: "child".to_owned(),
            condition: Some("missing.enabled, child.enabled".to_owned()),
            tags: vec!["extra".to_owned()],
            ..Dependency::default()
        };
        let port = |set: Value| {
            let got = parent(dependency.clone()).install_values(values(set));
            lookup(&got, "child.port").cloned()
        };
        assert_eq!(port(json!({})), Some(json!(80)));
        assert_eq!(port(json!({"child": {"enabled": false}})), None);
        assert_eq!(port(json!({"tags": {"extra": false}})), None);
        let both = json!({"child": {"enabled": true}, "tags": {"extra": false}});
        assert_eq!(port(both), Some(json!(80)));
    }

    /// Both charts default `child.probe.httpGet`; the person's `null` removes it, as with Helm,
    /// and leaves only their `exec`.
    #[test]
    fn a_null_for_a_subchart_value_removes_the_subchart_default_too() {
        let mut chart = parent(Dependency {
            name: "child".to_owned(),
            ..Dependency::default()
        });
        chart.defaults = values(json!({"child": {"probe": {"httpGet": {"path": "/"}}}}));
        if let Some(child) = chart.subcharts.first_mut() {
            child.defaults = values(json!({"probe": {"httpGet": {"path": "/healthz"}}}));
        }
        let set =
            values(json!({"child": {"probe": {"httpGet": null, "exec": {"command": ["true"]}}}}));
        let got = chart.install_values(set);
        assert_eq!(
            lookup(&got, "child.probe"),
            Some(&json!({"exec": {"command": ["true"]}}))
        );
    }

    /// The child exports `data` and has `service`; the parent imports both, and its own `web.tls`
    /// wins over the imported one.
    #[test]
    fn imported_values_go_under_the_parent_values() {
        let mut chart = parent(Dependency {
            name: "child".to_owned(),
            import_values: vec![
                Import::Exports("data".to_owned()),
                Import::Path {
                    child: "service".to_owned(),
                    parent: "web".to_owned(),
                },
            ],
            ..Dependency::default()
        });
        chart.defaults = values(json!({"web": {"tls": false}}));
        if let Some(child) = chart.subcharts.first_mut() {
            child.defaults = values(json!({
                "exports": {"data": {"port": 80}},
                "service": {"tls": true, "name": "child"},
            }));
        }
        let schema = br#"{"type": "object", "required": ["port"],
            "properties": {"port": {"type": "integer"}}}"#;
        assert_eq!(problems("app", schema, &chart, Values::new()), []);
        let got = chart.install_values(values(json!({"port": 81})));
        assert_eq!(got.get("port"), Some(&json!(81)));
        assert_eq!(
            got.get("web"),
            Some(&json!({"tls": false, "name": "child"}))
        );
    }

    #[test]
    fn an_import_value_is_read_from_a_chart_yaml() {
        let text = "name: parent\ndependencies:\n  - name: child\n    import-values:\n      - data\n      - child: a.b\n        parent: c\n";
        let meta: Metadata = serde_saphyr::from_str(text).unwrap();
        let imports = &meta.dependencies.first().unwrap().import_values;
        assert!(
            matches!(imports.as_slice(), [Import::Exports(d), Import::Path { child, parent }]
            if d == "data" && child == "a.b" && parent == "c")
        );
    }
}
