//! Helm values of a release: the release's own and what other components contribute.
#![expect(
    clippy::disallowed_types,
    reason = "Helm values are YAML of any shape, which the chart reads"
)]

use serde_json::{Map, Value};

use crate::component::HelmRelease;

/// A values document: a YAML mapping.
pub type Values = Map<String, Value>;

/// A path that does not fit the values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValuesError {
    /// The path runs into a value that is no mapping or list.
    #[error("cannot set {key} inside a {found}")]
    Path {
        /// The key of the path.
        key: String,
        /// What is there.
        found: &'static str,
    },
    /// The path gives a key, not an index, for a list.
    #[error("{key} is a list")]
    NotIndex {
        /// The key of the list.
        key: String,
    },
}

/// Merges `src` into `dst`: a mapping in both merges key by key; anything else in `src` replaces.
pub fn merge(dst: &mut Values, src: Values) {
    for (key, value) in src {
        match (dst.get_mut(&key), value) {
            (Some(Value::Object(d)), Value::Object(s)) => merge(d, s),
            (_, value) => {
                dst.insert(key, value);
            }
        }
    }
}

/// Sets `value` at a dotted `path`, such as `controller.replicas` or `args.0`.
///
/// A missing key becomes a list when the next key is a number and a mapping otherwise; a list
/// grows with empty mappings up to the index.
///
/// An installer uses it to write each generated value into the person's layer.
///
/// # Errors
///
/// The path runs into a scalar, or gives a list a key that is no index.
pub fn set_path(values: &mut Values, path: &str, value: Value) -> Result<(), ValuesError> {
    let keys: Vec<&str> = path.split('.').collect();
    let mut node = values;
    let mut rest = keys.as_slice();
    loop {
        let Some((key, next)) = rest.split_first() else {
            return Ok(());
        };
        let Some(after) = next.first() else {
            node.insert((*key).to_owned(), value);
            return Ok(());
        };
        let child = node.entry(*key).or_insert_with(|| {
            if after.parse::<usize>().is_ok() {
                Value::Array(Vec::new())
            } else {
                Value::Object(Map::new())
            }
        });
        match child {
            Value::Object(map) => {
                node = map;
                rest = next;
            }
            Value::Array(list) => {
                let Ok(index) = after.parse::<usize>() else {
                    return Err(ValuesError::NotIndex {
                        key: (*key).to_owned(),
                    });
                };
                while list.len() <= index {
                    list.push(Value::Object(Map::new()));
                }
                let Some(slot) = list.get_mut(index) else {
                    return Ok(());
                };
                let Some(deeper) = next.get(1..).filter(|d| !d.is_empty()) else {
                    *slot = value;
                    return Ok(());
                };
                let Value::Object(map) = slot else {
                    return Err(ValuesError::Path {
                        key: (*after).to_owned(),
                        found: kind(slot),
                    });
                };
                node = map;
                rest = deeper;
            }
            other @ (Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)) => {
                return Err(ValuesError::Path {
                    key: (*after).to_owned(),
                    found: kind(other),
                });
            }
        }
    }
}

const fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "list",
        Value::Object(_) => "mapping",
    }
}

/// The values a chart release installs with: its own values, then `contributed`, what the
/// components installed before it add
/// ([`Contributions::to`](crate::contributions::Contributions::to)).
///
/// This is the catalog's layer, the `HelmChart`. What a person sets is in the person's own
/// layer, which helm-controller merges over it.
#[must_use]
pub fn release_values(release: &HelmRelease, contributed: Values) -> Values {
    let mut values = release.values.clone();
    merge(&mut values, contributed);
    values
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(value: Value) -> Values {
        let Value::Object(m) = value else {
            unreachable!()
        };
        m
    }

    #[test]
    fn merge_joins_mappings_and_replaces_the_rest() {
        let mut dst = map(json!({"a": {"x": 1, "y": [1]}, "b": 1}));
        merge(
            &mut dst,
            map(json!({"a": {"y": [2], "z": 3}, "b": {"c": 1}})),
        );
        assert_eq!(
            Value::Object(dst),
            json!({"a": {"x": 1, "y": [2], "z": 3}, "b": {"c": 1}})
        );
    }

    #[test]
    fn set_path_makes_mappings_and_lists() {
        let mut values = Values::new();
        set_path(&mut values, "a.b", json!(1)).unwrap();
        set_path(&mut values, "l.1.name", json!("x")).unwrap();
        set_path(&mut values, "s.0", json!(true)).unwrap();
        assert_eq!(
            Value::Object(values),
            json!({"a": {"b": 1}, "l": [{}, {"name": "x"}], "s": [true]})
        );
    }

    #[test]
    fn set_path_refuses_to_go_through_a_scalar() {
        let mut values = map(json!({"a": 1, "l": [1]}));
        assert!(matches!(
            set_path(&mut values, "a.b", json!(1)),
            Err(ValuesError::Path { .. })
        ));
        assert!(matches!(
            set_path(&mut values, "l.key", json!(1)),
            Err(ValuesError::NotIndex { .. })
        ));
        assert!(matches!(
            set_path(&mut values, "l.0.x", json!(1)),
            Err(ValuesError::Path { .. })
        ));
    }
}
