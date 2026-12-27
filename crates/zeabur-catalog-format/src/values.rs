//! Helm values of a release: the release's own and what other components contribute.
#![expect(
    clippy::disallowed_types,
    reason = "Helm values are YAML of any shape, which the chart reads"
)]

use serde_json::{Map, Value};

use crate::component::HelmRelease;
use crate::input::{Input, InputValue, VALUE};

/// A values document: a YAML mapping.
pub type Values = Map<String, Value>;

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

/// Checks the positions an input addresses in a replacement list.
///
/// # Errors
///
/// A named item in the catalog is absent or has another name in the layer.
pub fn check_targets(layer: &Values, catalog: &Values, input: &Input) -> Result<(), String> {
    for op in input.patches.iter().flat_map(|patch| &patch.patch) {
        let Some((keys, _)) = op.assignment() else {
            continue;
        };
        let Some((first, rest)) = keys.split_first() else {
            continue;
        };
        let mut base = catalog.get(first);
        let mut actual = layer.get(first);
        for key in rest {
            match base {
                Some(Value::Object(map)) => {
                    base = map.get(key);
                    actual = actual.and_then(Value::as_object).and_then(|m| m.get(key));
                }
                Some(Value::Array(items)) => {
                    let (Some(list), Ok(index)) = (actual, key.parse::<usize>()) else {
                        break;
                    };
                    base = items.get(index);
                    actual = list.as_array().and_then(|a| a.get(index));
                    if let Some(name) = base.and_then(item_name)
                        && actual.and_then(item_name) != Some(name)
                    {
                        return Err(format!(
                            "input {}: /{} no longer selects the same named list item",
                            input.name,
                            keys.join("/")
                        ));
                    }
                }
                _ => break,
            }
        }
    }
    Ok(())
}

fn item_name(item: &Value) -> Option<&str> {
    item.as_object()?.get("name")?.as_str()
}

/// Writes or clears all operations of a Helm input in the person's layer.
/// Use the inputs of one release. An empty field clears its overrides.
///
/// # Errors
///
/// The patch does not address Helm values or its path no longer fits.
pub fn set_input(
    layer: &mut Values,
    catalog: &Values,
    input: &Input,
    value: Option<&InputValue>,
) -> Result<(), String> {
    check_targets(layer, catalog, input)?;
    let value = value
        .filter(|v| !v.is_empty() && !matches!(v, InputValue::List(items) if items.is_empty()));
    let value = value
        .map(serde_json::to_value)
        .transpose()
        .map_err(|e| e.to_string())?;
    let mut next = layer.clone();
    for patch in &input.patches {
        if patch.target.is_some() {
            return Err("expected a Helm patch".into());
        }
        for op in &patch.patch {
            let (keys, literal) = op.assignment().ok_or("expected add or replace")?;
            let replacement = value
                .as_ref()
                .map(|v| if literal == VALUE { v } else { literal });
            assign(&mut next, catalog, &keys, replacement)?;
        }
    }
    *layer = next;
    Ok(())
}

/// Helm merges mappings but replaces the first list on the path in full.
#[expect(
    clippy::disallowed_methods,
    reason = "the values of charts have any shape"
)]
fn assign(
    layer: &mut Values,
    base: &Values,
    path: &[String],
    value: Option<&Value>,
) -> Result<(), String> {
    let (key, rest) = path.split_first().ok_or("empty Helm path")?;
    if rest.is_empty() {
        if let Some(value) = value {
            layer.insert(key.clone(), value.clone());
        } else {
            layer.remove(key);
        }
        return Ok(());
    }
    if value.is_none() && !layer.contains_key(key) {
        return Ok(());
    }
    let default = base.get(key);
    let node = layer.entry(key.clone()).or_insert_with(|| {
        default
            .filter(|v| v.is_array())
            .cloned()
            .unwrap_or_else(|| Value::Object(Values::new()))
    });
    let remove = match node {
        Value::Object(map) => {
            let empty = Values::new();
            let base = default.and_then(Value::as_object).unwrap_or(&empty);
            assign(map, base, rest, value)?;
            map.is_empty()
        }
        Value::Array(_) => {
            let (leaf, parents) = rest.split_last().ok_or("missing list index")?;
            let mut parent = &mut *node;
            let mut original = default;
            for part in parents {
                if let Value::Array(items) = parent {
                    let i = part.parse::<usize>().map_err(|e| e.to_string())?;
                    parent = items.get_mut(i).ok_or("missing list item")?;
                    original = original.and_then(|v| v.get(i));
                } else {
                    parent = parent.get_mut(part).ok_or("missing field in list item")?;
                    original = original.and_then(|v| v.get(part));
                }
            }
            match parent {
                Value::Object(map) => {
                    if let Some(v) = value.or_else(|| original.and_then(|v| v.get(leaf))) {
                        map.insert(leaf.clone(), v.clone());
                    } else {
                        map.remove(leaf);
                    }
                }
                Value::Array(items) => {
                    let i = leaf.parse::<usize>().map_err(|e| e.to_string())?;
                    let slot = items.get_mut(i).ok_or("missing list item")?;
                    *slot = value
                        .or_else(|| original.and_then(|v| v.get(i)))
                        .ok_or("missing default")?
                        .clone();
                }
                Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                    return Err(format!("cannot edit a scalar inside {key}"));
                }
            }
            value.is_none() && Some(&*node) == default
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            return Err(format!("cannot set a field inside {key}"));
        }
    };
    if remove {
        layer.remove(key);
    }
    Ok(())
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
}
