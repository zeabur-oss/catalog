//! The checks of a release's `settings`, a JSON Schema (draft 2020-12) over the values a person
//! may set [component-format].
//!
//! The `jsonschema` crate checks every keyword, with the options that `zeabur-catalog check` uses.
//!
//! [component-format]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/component-format.mdx

#![expect(
    clippy::disallowed_types,
    reason = "Helm values and a JSON Schema, of any chart's shape"
)]

use jsonschema::paths::LocationSegment;
use serde_json::{Map, Value};
use zeabur_catalog_format::input::ValueProblem;

use crate::dns::is_dns_label;

/// Where the values a person sets fail a release's `settings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsProblem {
    /// The dotted path of the value; empty for the values as a whole.
    pub at: String,
    /// What the value does not meet.
    pub unmet: Unmet,
}

/// What a value does not meet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unmet {
    /// The `settings` schema refuses the value, in the validator's words.
    Schema(String),
    /// The `settings` are not a valid JSON Schema.
    BadSchema(String),
    /// A required input needs a value that is not null.
    Required,
    /// An inline release's input refuses the value.
    Input(ValueProblem),
    /// An inline release has no input of this name.
    NoInput,
}

impl std::fmt::Display for SettingsProblem {
    /// `<dotted path>: <what is wrong>`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = if self.at.is_empty() {
            "the values"
        } else {
            &self.at
        };
        match &self.unmet {
            Unmet::Schema(message) | Unmet::BadSchema(message) => write!(f, "{name}: {message}"),
            Unmet::Required => write!(f, "{name}: needs a value"),
            Unmet::Input(problem) => write!(f, "{name}: {problem}"),
            Unmet::NoInput => write!(f, "{name}: is not an input"),
        }
    }
}

/// The validator of a release's `settings`, a JSON Schema of draft 2020-12 that asserts `format`.
/// `format: namespace` is a namespace name, an RFC 1123 label.
///
/// # Errors
///
/// `settings` is not a valid JSON Schema.
pub fn validator(settings: &Map<String, Value>) -> Result<jsonschema::Validator, String> {
    jsonschema::draft202012::options()
        .should_validate_formats(true)
        .with_format("namespace", is_dns_label)
        .build(&Value::Object(settings.clone()))
        .map_err(|e| e.to_string())
}

/// The problems of `values` against `schema`. Empty when the values pass. A `schema` that is not
/// a valid JSON Schema is one problem.
#[must_use]
pub fn problems(schema: &Map<String, Value>, values: &Map<String, Value>) -> Vec<SettingsProblem> {
    let validator = match validator(schema) {
        Ok(validator) => validator,
        Err(message) => {
            return vec![SettingsProblem {
                at: String::new(),
                unmet: Unmet::BadSchema(message),
            }];
        }
    };
    let mut found: Vec<SettingsProblem> = validator
        .iter_errors(&Value::Object(values.clone()))
        .map(|error| SettingsProblem {
            at: dotted(error.instance_path()),
            unmet: Unmet::Schema(error.to_string()),
        })
        .collect();
    found.sort_by(|a, b| a.at.cmp(&b.at));
    found
}

/// The dotted path of a location in the values.
fn dotted(location: &jsonschema::paths::Location) -> String {
    location
        .into_iter()
        .map(|segment| match segment {
            LocationSegment::Property(key) => key.to_string(),
            LocationSegment::Index(index) => index.to_string(),
        })
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(value: Value) -> Map<String, Value> {
        let Value::Object(m) = value else {
            unreachable!()
        };
        m
    }

    /// The problems of `values` against `schema`, as their text.
    fn text(schema: &Map<String, Value>, values: &Map<String, Value>) -> Vec<String> {
        problems(schema, values)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn a_required_value_inside_a_list_item_is_named_by_its_path() {
        let schema = map(json!({
            "type": "object",
            "required": ["store"],
            "properties": {"store": {"type": "array", "items": {
                "type": "object",
                "required": ["bucket"],
                "properties": {"bucket": {"type": "string"}, "provider": {"const": "aws"}}
            }}}
        }));
        assert_eq!(
            text(&schema, &Map::new()),
            ["the values: \"store\" is a required property"]
        );
        assert_eq!(
            text(&schema, &map(json!({"store": [{"provider": "gcp"}]}))),
            [
                "store.0: \"bucket\" is a required property",
                "store.0.provider: \"aws\" was expected"
            ]
        );
        let set = map(json!({"store": [{"bucket": "b", "provider": "aws"}]}));
        assert_eq!(text(&schema, &set), Vec::<String>::new());
    }

    #[test]
    fn a_value_of_another_type_or_outside_the_enum_is_a_problem() {
        let schema = map(json!({"properties": {
            "on": {"type": "boolean"},
            "mode": {"enum": ["a", "b"]},
            "n": {"type": ["integer", "null"]}
        }}));
        let found = text(&schema, &map(json!({"on": "yes", "mode": "c", "n": 1.5})));
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].starts_with("mode: "), "{found:?}");
        assert!(found[1].starts_with("n: "), "{found:?}");
        assert!(found[2].starts_with("on: "), "{found:?}");
        assert_eq!(
            text(&schema, &map(json!({"on": true, "n": null}))),
            Vec::<String>::new()
        );
    }

    /// The settings of the SeaweedFS operator: `watchNamespaces` and a cluster-wide RBAC exclude
    /// each other, and a namespace is a DNS label.
    fn watch_schema() -> Map<String, Value> {
        map(json!({
            "type": "object",
            "properties": {
                "watchNamespaces": {
                    "type": "array",
                    "minItems": 1,
                    "items": {"type": "string", "format": "namespace"}
                },
                "rbac": {"type": "object", "properties": {"clusterWide": {"type": "boolean"}}}
            },
            "not": {
                "required": ["watchNamespaces", "rbac"],
                "properties": {"rbac": {"required": ["clusterWide"], "properties": {"clusterWide": {"const": true}}}}
            }
        }))
    }

    #[test]
    fn a_keyword_that_the_old_walk_ignored_is_checked() {
        let schema = watch_schema();
        let both = map(json!({"watchNamespaces": ["a"], "rbac": {"clusterWide": true}}));
        assert_eq!(text(&schema, &both).len(), 1);
        let empty = map(json!({"watchNamespaces": []}));
        assert_eq!(text(&schema, &empty).len(), 1);
        let bad = map(json!({"watchNamespaces": ["Not_A_Namespace"]}));
        assert_eq!(text(&schema, &bad).len(), 1);
        let fine = map(json!({"watchNamespaces": ["a", "b"], "rbac": {"clusterWide": false}}));
        assert_eq!(text(&schema, &fine), Vec::<String>::new());
    }

    #[test]
    fn a_schema_that_is_not_a_json_schema_is_a_problem() {
        let schema = map(json!({"type": 7}));
        let found = problems(&schema, &Map::new());
        assert_eq!(found.len(), 1);
        assert!(matches!(found[0].unmet, Unmet::BadSchema(_)));
    }
}
