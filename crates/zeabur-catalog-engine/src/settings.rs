//! The checks of a release's `settings`, a JSON Schema (draft 2020-12) over the values a person
//! may set [component-format].
//!
//! The engine checks the keywords that the catalog's settings use: `type`, `properties`,
//! `required`, `items`, `prefixItems`, `enum` and `const`. It ignores the other keywords, so a
//! value that this check passes can still fail the chart's own schema.
//!
//! [component-format]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/component-format.mdx

#![expect(
    clippy::disallowed_types,
    reason = "Helm values and a JSON Schema, of any chart's shape"
)]

use serde_json::{Map, Value};
use zeabur_catalog_format::input::ValueProblem;

/// Where the values a person sets fail a release's `settings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsProblem {
    /// The dotted path of the value; empty for the values as a whole.
    pub at: String,
    /// What the value does not meet.
    pub unmet: Unmet,
}

/// The keyword of `settings` that a value does not meet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unmet {
    /// `const`: the value must be this one.
    Const(Value),
    /// `enum`: the value must be one of these.
    Enum(Vec<Value>),
    /// `type`: the value must be of this type, one name or a list of names.
    Type(Value),
    /// `required`: the key needs a value that is not null.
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
            Unmet::Const(want) => write!(f, "{name}: must be {want}"),
            Unmet::Enum(allowed) => {
                write!(
                    f,
                    "{name}: must be one of {}",
                    Value::Array(allowed.clone())
                )
            }
            Unmet::Type(kind) => write!(f, "{name}: must be of type {kind}"),
            Unmet::Required => write!(f, "{name}: needs a value"),
            Unmet::Input(problem) => write!(f, "{name}: {problem}"),
            Unmet::NoInput => write!(f, "{name}: is not an input"),
        }
    }
}

/// The problems of `values` against `schema`. Empty when the values pass.
#[must_use]
pub fn problems(schema: &Map<String, Value>, values: &Map<String, Value>) -> Vec<SettingsProblem> {
    let mut found = Vec::new();
    check(schema, &Value::Object(values.clone()), "", &mut found);
    found
}

fn check(schema: &Map<String, Value>, value: &Value, at: &str, found: &mut Vec<SettingsProblem>) {
    let problem = |unmet: Unmet| SettingsProblem {
        at: at.to_owned(),
        unmet,
    };
    if let Some(want) = schema.get("const")
        && want != value
    {
        found.push(problem(Unmet::Const(want.clone())));
        return;
    }
    if let Some(Value::Array(allowed)) = schema.get("enum")
        && !allowed.contains(value)
    {
        found.push(problem(Unmet::Enum(allowed.clone())));
        return;
    }
    if let Some(kind) = schema.get("type")
        && !type_admits(kind, value)
    {
        found.push(problem(Unmet::Type(kind.clone())));
        return;
    }
    match value {
        Value::Object(fields) => {
            if let Some(Value::Array(required)) = schema.get("required") {
                for key in required.iter().filter_map(Value::as_str) {
                    if fields.get(key).is_none_or(Value::is_null) {
                        found.push(SettingsProblem {
                            at: join(at, key),
                            unmet: Unmet::Required,
                        });
                    }
                }
            }
            if let Some(Value::Object(properties)) = schema.get("properties") {
                for (key, sub) in properties {
                    if let (Some(v), Value::Object(sub)) = (fields.get(key), sub) {
                        check(sub, v, &join(at, key), found);
                    }
                }
            }
        }
        Value::Array(list) => {
            let prefix = match schema.get("prefixItems") {
                Some(Value::Array(prefix)) => prefix.as_slice(),
                _ => &[],
            };
            for (index, item) in list.iter().enumerate() {
                let sub = prefix.get(index).or_else(|| schema.get("items"));
                if let Some(Value::Object(sub)) = sub {
                    check(sub, item, &join(at, &index.to_string()), found);
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn join(at: &str, key: &str) -> String {
    if at.is_empty() {
        key.to_owned()
    } else {
        format!("{at}.{key}")
    }
}

/// Whether `value` is of the JSON Schema `type` `kind`: one name or a list of names.
fn type_admits(kind: &Value, value: &Value) -> bool {
    let one = |name: &str| match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "number" => value.is_number(),
        "integer" => value.as_f64().is_some_and(|n| n.fract() == 0.0),
        "null" => value.is_null(),
        _ => true,
    };
    match kind {
        Value::String(name) => one(name),
        Value::Array(names) => names.iter().filter_map(Value::as_str).any(one),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Object(_) => true,
    }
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
        assert_eq!(text(&schema, &Map::new()), ["store: needs a value"]);
        assert_eq!(
            text(&schema, &map(json!({"store": [{"provider": "gcp"}]}))),
            [
                "store.0.bucket: needs a value",
                "store.0.provider: must be \"aws\""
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
        assert_eq!(
            text(&schema, &map(json!({"on": "yes", "mode": "c", "n": 1.5}))),
            [
                "mode: must be one of [\"a\",\"b\"]",
                "n: must be of type [\"integer\",\"null\"]",
                "on: must be of type \"boolean\""
            ]
        );
        assert_eq!(
            text(&schema, &map(json!({"on": true, "n": null}))),
            Vec::<String>::new()
        );
    }
}
