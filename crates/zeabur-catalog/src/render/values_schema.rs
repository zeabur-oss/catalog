//! The check of a chart release's values against the `values.schema.json` of its chart, the
//! schema that the API publishes for installers.
#![expect(
    clippy::disallowed_types,
    reason = "a chart's values and its schema are JSON of any shape"
)]

use serde_json::Value;
use zeabur_catalog_format::component::HelmRelease;
use zeabur_catalog_format::problem::RenderProblem;
use zeabur_catalog_format::values::Values;

use super::Cache;
use crate::check::field_path;

/// The file of a chart that holds the JSON Schema of its values.
pub(crate) const FILE: &str = "values.schema.json";

/// What the `values.schema.json` of the chart of `release` finds in `values`, the values that
/// the release installs with. Nothing when the chart has no such file.
pub(crate) fn check(cache: &Cache, release: &HelmRelease, values: Values) -> Vec<RenderProblem> {
    let files = cache.chart_file(release, FILE).and_then(|schema| {
        let defaults = cache.chart_file(release, "values.yaml")?;
        Ok(schema.map(|schema| (schema, defaults.unwrap_or_default())))
    });
    match files {
        Ok(Some((schema, defaults))) => problems(&release.name, &schema, &defaults, values),
        Ok(None) => Vec::new(),
        Err(message) => vec![RenderProblem::ValuesSchema {
            release: release.name.clone(),
            message,
        }],
    }
}

/// What `schema` finds in `values` over `defaults`, the chart's `values.yaml`, as Helm validates
/// them. The draft is the one that the schema's `$schema` names, and 2020-12 without one.
fn problems(release: &str, schema: &[u8], defaults: &[u8], values: Values) -> Vec<RenderProblem> {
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
    let text = String::from_utf8_lossy(defaults);
    let mut merged = match serde_saphyr::from_str::<Option<Values>>(&text) {
        Ok(defaults) => defaults.unwrap_or_default(),
        Err(e) => return failed(format!("values.yaml of the chart: {e}")),
    };
    coalesce(&mut merged, values);
    let merged = Value::Object(merged);
    validator
        .iter_errors(&merged)
        .map(|error| RenderProblem::ChartValues {
            release: release.to_owned(),
            value: field_path(error.instance_path()),
            message: error.to_string(),
        })
        .collect()
}

/// Merges `src` over `dst` as Helm merges a person's values over a chart's: a mapping in both
/// merges key by key, `null` removes the key, and anything else replaces.
fn coalesce(dst: &mut Values, src: Values) {
    for (key, value) in src {
        match (dst.get_mut(&key), value) {
            (_, Value::Null) => {
                dst.remove(&key);
            }
            (Some(Value::Object(d)), Value::Object(s)) => coalesce(d, s),
            (_, value) => {
                dst.insert(key, value);
            }
        }
    }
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
            defaults,
            values(json!({"replicas": 2})),
        );
        assert_eq!(found, []);
    }

    #[test]
    fn a_value_the_schema_refuses_names_its_path() {
        let defaults = b"image:\n  tag: v1\n";
        let set = values(json!({"replicas": 0, "image": {"tag": 3}}));
        let found = problems("app", DRAFT7.as_bytes(), defaults, set);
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
            defaults,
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
        assert_eq!(problems("app", declared.as_bytes(), b"", set.clone()), []);
        assert_eq!(
            paths(&problems("app", schema.as_bytes(), b"", set)),
            ["tag"]
        );
    }

    #[test]
    fn a_schema_that_is_no_json_or_names_another_file_is_a_problem() {
        let remote = br#"{"$ref": "https://example.com/values.schema.json"}"#;
        for schema in [&b"{"[..], remote] {
            let found = problems("app", schema, b"", Values::new());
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
            problems("app", schema, b"# none\n", values(json!({"a": 1}))),
            []
        );
    }
}
