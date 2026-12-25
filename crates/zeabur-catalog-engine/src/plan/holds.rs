//! Whether an object on the cluster already holds what a step writes.

use std::collections::BTreeMap;

use k8s_openapi::Resource as _;
use k8s_openapi::api::core::v1::{Namespace, Secret};
use kube_core::DynamicObject;
use serde::Deserialize;
use zeabur_catalog_format::values::Values;

use crate::objects::{
    HelmChart, HelmChartConfig, HelmChartConfigSpec, INPUTS, SETTINGS_FIELD_MANAGER, SOURCE_DIGEST,
};
use crate::pod_security::Level;
use crate::steps::POD_SECURITY_MODES;

/// An object whose content the plan cannot read as the type of its kind.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HoldsError {
    /// The `spec` of a `HelmChartConfig` is not the shape the kind has.
    #[error("the spec of HelmChartConfig {name} cannot be read: {message}")]
    Spec {
        /// The object.
        name: String,
        /// The parser's message.
        message: String,
    },
    /// The `fieldsV1` of a field manager's entry is not a set of fields.
    #[error("the managed fields of {manager} in {name} cannot be read: {message}")]
    FieldsV1 {
        /// The object.
        name: String,
        /// The field manager.
        manager: String,
        /// The parser's message.
        message: String,
    },
}

/// Whether `found` already holds what `desired` writes.
///
/// The kinds whose content a setting or a catalog release changes are compared: the `spec` of a
/// `HelmChart` or `HelmChartConfig`, a Secret's `data`, and the labels of a namespace. Other
/// kinds hold it once they exist with the [`SOURCE_DIGEST`] and the [`INPUTS`] `desired` has, so
/// an object from another catalog file or with other inputs is written again. A step with an
/// object that does not hold it is written again.
///
/// # Errors
///
/// A `HelmChartConfig` has a `spec`, or a `fieldsV1` of [`SETTINGS_FIELD_MANAGER`], that cannot
/// be read.
pub fn holds(desired: &DynamicObject, found: &DynamicObject) -> Result<bool, HoldsError> {
    let field = match desired.types.as_ref().map(|t| t.kind.as_str()) {
        Some(HelmChartConfig::KIND) => {
            // The person's layer: a key that the layer leaves out is removed.
            if let Some(layer) = spec_of(desired)?.values {
                return layer_holds(&layer, found);
            }
            "spec"
        }
        Some(HelmChart::KIND) => "spec",
        Some(Secret::KIND) => "data",
        Some(Namespace::KIND) => {
            return Ok(labels_hold(desired, found) && same_source(desired, found));
        }
        _ => return Ok(same_source(desired, found)),
    };
    Ok(field_covers(desired, found, field))
}

/// Whether `found` lacks what `desired` writes, or what `again`, a later write of the same
/// object, writes.
///
/// # Errors
///
/// See [`holds`].
pub fn lacks(
    desired: &DynamicObject,
    again: Option<&DynamicObject>,
    found: &DynamicObject,
) -> Result<bool, HoldsError> {
    if holds(desired, found)? {
        return Ok(false);
    }
    Ok(!again.map(|d| holds(d, found)).transpose()?.unwrap_or(false))
}

/// The `spec` of a `HelmChartConfig`.
fn spec_of(object: &DynamicObject) -> Result<HelmChartConfigSpec, HoldsError> {
    #[derive(Deserialize)]
    struct Body {
        #[serde(default)]
        spec: HelmChartConfigSpec,
    }
    Body::deserialize(&object.data)
        .map(|body| body.spec)
        .map_err(|e| HoldsError::Spec {
            name: object.metadata.name.clone().unwrap_or_default(),
            message: e.to_string(),
        })
}

/// Whether the cluster's `spec.values` holds the person's layer: every key of the layer, with its
/// value, and no other key that [`SETTINGS_FIELD_MANAGER`] owns. A `null` in the layer is a value
/// that removes the chart's default, so only a `null` in the cluster holds it. A key that another
/// field manager set (`kubectl`) stays after an apply that leaves it out [ssa], so it does not
/// count. An object without field managers holds only the same values.
///
/// [ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
fn layer_holds(layer: &Values, found: &DynamicObject) -> Result<bool, HoldsError> {
    let found_values = spec_of(found)?.values.unwrap_or_default();
    let Some(entries) = found.metadata.managed_fields.as_ref() else {
        return Ok(&found_values == layer);
    };
    if !values_cover(&found_values, layer) {
        return Ok(false);
    }
    let mut owned = Vec::new();
    for entry in entries
        .iter()
        .filter(|e| e.manager.as_deref() == Some(SETTINGS_FIELD_MANAGER))
    {
        let Some(fields) = &entry.fields_v1 else {
            continue;
        };
        let set = FieldSet::deserialize(&fields.0).map_err(|e| HoldsError::FieldsV1 {
            name: found.metadata.name.clone().unwrap_or_default(),
            manager: SETTINGS_FIELD_MANAGER.to_owned(),
            message: e.to_string(),
        })?;
        if let Some(values) = set.field("spec").and_then(|spec| spec.field("values")) {
            values.leaves(&mut Vec::new(), &mut owned);
        }
    }
    Ok(owned.iter().all(|path| in_layer(layer, path)))
}

/// Whether the layer has a value at `path`: a key of the layer, then keys of the mappings below.
#[expect(
    clippy::disallowed_methods,
    reason = "Helm values are of any shape, walked by key"
)]
fn in_layer(layer: &Values, path: &[String]) -> bool {
    let Some((first, rest)) = path.split_first() else {
        return true;
    };
    layer.get(first).is_some_and(|value| {
        rest.iter()
            .try_fold(value, |v, key| v.get(key.as_str()))
            .is_some()
    })
}

/// A `fieldsV1` set, the fields of an object with the set below each, from the Kubernetes API
/// server's managed fields [fieldsv1].
///
/// [fieldsv1]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#fieldsv1
#[derive(Debug, Default, Deserialize)]
struct FieldSet(BTreeMap<FieldKey, Self>);

/// A key of a `fieldsV1` set.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
enum FieldKey {
    /// `f:<name>`, a field of an object.
    Field(String),
    /// `k:<json>`, an item of a list that merges by key.
    Item(String),
    /// `v:<json>`, a value of a set list.
    Member(String),
    /// `i:<n>`, the item of a list at an index.
    Index(usize),
    /// `.`, the field itself.
    Itself,
}

/// A key of a `fieldsV1` set that is none of the five kinds.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} is not a fieldsV1 key")]
struct BadFieldKey(String);

impl TryFrom<String> for FieldKey {
    type Error = BadFieldKey;

    fn try_from(key: String) -> Result<Self, BadFieldKey> {
        if key == "." {
            return Ok(Self::Itself);
        }
        let Some((kind, rest)) = key.split_once(':') else {
            return Err(BadFieldKey(key));
        };
        match kind {
            "f" => Ok(Self::Field(rest.to_owned())),
            "k" => Ok(Self::Item(rest.to_owned())),
            "v" => Ok(Self::Member(rest.to_owned())),
            "i" => rest.parse().ok().map(Self::Index).ok_or(BadFieldKey(key)),
            _ => Err(BadFieldKey(key)),
        }
    }
}

impl FieldSet {
    /// The set below the field `name`.
    fn field(&self, name: &str) -> Option<&Self> {
        self.0.get(&FieldKey::Field(name.to_owned()))
    }

    /// The paths of the leaves: the fields under which the set lists no field.
    fn leaves(&self, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
        let children: Vec<(&str, &Self)> = self
            .0
            .iter()
            .filter_map(|(key, set)| match key {
                FieldKey::Field(name) => Some((name.as_str(), set)),
                FieldKey::Item(_) | FieldKey::Member(_) | FieldKey::Index(_) | FieldKey::Itself => {
                    None
                }
            })
            .collect();
        if children.is_empty() {
            if !path.is_empty() {
                out.push(path.clone());
            }
            return;
        }
        for (name, child) in children {
            path.push(name.to_owned());
            child.leaves(path, out);
            path.pop();
        }
    }
}

/// Whether `found` was written from the catalog file and the inputs of `desired`.
fn same_source(desired: &DynamicObject, found: &DynamicObject) -> bool {
    [SOURCE_DIGEST, INPUTS].into_iter().all(|key| {
        annotation(desired, key).is_none_or(|wanted| annotation(found, key) == Some(wanted))
    })
}

fn annotation<'a>(object: &'a DynamicObject, key: &str) -> Option<&'a String> {
    object.metadata.annotations.as_ref()?.get(key)
}

/// Whether the namespace `found` has the labels of `desired`. A Pod Security level that allows
/// more holds too: components that declare different levels can share a namespace, and the one
/// that needs less must not take the level from the other.
fn labels_hold(desired: &DynamicObject, found: &DynamicObject) -> bool {
    let labels = found.metadata.labels.as_ref();
    let allows = |held: &str, wanted: &str| {
        Level::parse(held)
            .zip(Level::parse(wanted))
            .is_some_and(|(held, wanted)| held <= wanted)
    };
    desired
        .metadata
        .labels
        .iter()
        .flatten()
        .all(|(key, wanted)| {
            labels.and_then(|l| l.get(key)).is_some_and(|held| {
                held == wanted || POD_SECURITY_MODES.contains(&key.as_str()) && allows(held, wanted)
            })
        })
}

/// What a `null` in `desired` means to [`covers`].
#[derive(Clone, Copy)]
enum Null {
    /// An unset field: any value holds it.
    MatchesAny,
    /// A value: only a `null` holds it. The API server keeps a `null` that an apply sets, so a
    /// missing field was never set to `null`.
    IsAValue,
}

/// Whether `found` has every field of `desired`'s `field` with the same value.
#[expect(
    clippy::disallowed_methods,
    reason = "the spec or data of any kind a step writes, compared by shape, an untyped edge"
)]
fn field_covers(desired: &DynamicObject, found: &DynamicObject, field: &str) -> bool {
    let empty = serde_json::Value::Null;
    covers(
        found.data.get(field).unwrap_or(&empty),
        desired.data.get(field).unwrap_or(&empty),
        Null::MatchesAny,
    )
}

/// Whether `found` holds every key of the layer `desired`, where a `null` is a value.
fn values_cover(found: &Values, desired: &Values) -> bool {
    covers(
        &serde_json::Value::Object(found.clone()),
        &serde_json::Value::Object(desired.clone()),
        Null::IsAValue,
    )
}

/// Whether every field of `desired` is in `found` with the same value.
#[expect(
    clippy::disallowed_types,
    reason = "the spec or data of any kind a step writes, compared by shape, an untyped edge"
)]
fn covers(found: &serde_json::Value, desired: &serde_json::Value, null: Null) -> bool {
    use serde_json::Value;
    match (found, desired) {
        (Value::Object(found), Value::Object(desired)) => desired
            .iter()
            .all(|(k, v)| found.get(k).is_some_and(|f| covers(f, v, null))),
        (_, Value::Null) => matches!((found, null), (_, Null::MatchesAny) | (Value::Null, _)),
        _ => found == desired,
    }
}

#[cfg(test)]
#[expect(
    clippy::disallowed_types,
    reason = "objects of any kind, written as JSON"
)]
mod tests {
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::{FieldsV1, ManagedFieldsEntry};
    use serde_json::{Value, json};

    use super::*;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn held(desired: &DynamicObject, found: &DynamicObject) -> bool {
        holds(desired, found).unwrap()
    }

    /// Given what a step writes and what the cluster holds, when the plan compares them, then
    /// only an object that holds every written field counts as written.
    #[test]
    fn an_object_with_other_content_is_written_again() {
        let chart = object(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
            "metadata": {"name": "velero", "namespace": "kube-system"},
            "spec": {"chart": "velero", "version": "11.0.0", "valuesContent": "a: 1\n"},
        }));
        // The cluster adds fields; what the engine writes is still there.
        let mut found = chart.clone();
        found.data["spec"]["bootstrap"] = json!(false);
        found.data["status"] = json!({"jobName": "helm-install-velero"});
        assert!(held(&chart, &found));
        let mut changed = found.clone();
        changed.data["spec"]["version"] = json!("10.0.0");
        assert!(!held(&chart, &changed));

        // The person's layer holds only when it is the same: a key it leaves out is removed.
        let config = object(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": "HelmChartConfig",
            "metadata": {"name": "velero", "namespace": "kube-system"},
            "spec": {"values": {"configuration": {"bucket": "backups"}, "schedules": {}}},
        }));
        let mut more = config.clone();
        more.data["spec"]["values"]["extra"] = json!(1);
        assert!(!held(&config, &more));
        assert!(held(&config, &config));
        // With field managers: a key that `kubectl` set holds, one the engine still owns does not.
        let managed = |owned: Value| {
            let mut found = more.clone();
            found.metadata.managed_fields = Some(vec![
                ManagedFieldsEntry {
                    manager: Some(SETTINGS_FIELD_MANAGER.to_owned()),
                    operation: Some("Apply".to_owned()),
                    fields_v1: Some(FieldsV1(json!({"f:spec": {"f:values": owned}}))),
                    ..ManagedFieldsEntry::default()
                },
                ManagedFieldsEntry {
                    manager: Some("kubectl".to_owned()),
                    operation: Some("Apply".to_owned()),
                    fields_v1: Some(FieldsV1(json!({"f:spec": {"f:values": {"f:extra": {}}}}))),
                    ..ManagedFieldsEntry::default()
                },
            ]);
            found
        };
        let ours = json!({"f:configuration": {"f:bucket": {}}, "f:schedules": {}});
        assert!(held(&config, &managed(ours.clone())));
        let mut stale = ours;
        stale["f:extra"] = json!({});
        assert!(!held(&config, &managed(stale)));

        let credentials = object(json!({
            "apiVersion": "v1", "kind": "Secret",
            "metadata": {"name": "velero-credentials", "namespace": "velero"},
            "data": {"cloud": "W2RlZmF1bHRd"},
        }));
        let mut other = credentials.clone();
        other.data["data"]["cloud"] = json!("b3RoZXI=");
        assert!(!held(&credentials, &other));
        assert!(held(&credentials, &credentials));

        let namespace = |annotations: Value| {
            object(json!({"apiVersion": "v1", "kind": "Namespace",
                          "metadata": {"name": "velero", "annotations": annotations}}))
        };
        let digest = |d: &str| json!({SOURCE_DIGEST: d});
        assert!(held(&namespace(json!({})), &namespace(json!({}))));
        assert!(held(&namespace(digest("h1:a")), &namespace(digest("h1:a"))));
        assert!(!held(
            &namespace(digest("h1:a")),
            &namespace(digest("h1:b"))
        ));
    }

    /// Given a person who changes a setting to `null`, when the plan compares the layer with the
    /// cluster, then the old value and a missing key do not hold it, and a `null` does.
    #[test]
    fn a_setting_changed_to_null_is_written() {
        let config = |values: Value| {
            object(json!({
                "apiVersion": "helm.cattle.io/v1", "kind": "HelmChartConfig",
                "metadata": {"name": "velero", "namespace": "kube-system"},
                "spec": {"values": values},
            }))
        };
        let owned = |mut found: DynamicObject| {
            found.metadata.managed_fields = Some(vec![ManagedFieldsEntry {
                manager: Some(SETTINGS_FIELD_MANAGER.to_owned()),
                operation: Some("Apply".to_owned()),
                fields_v1: Some(FieldsV1(
                    json!({"f:spec": {"f:values": {"f:a": {"f:foo": {}}}}}),
                )),
                ..ManagedFieldsEntry::default()
            }]);
            found
        };
        let desired = config(json!({"a": {"foo": null}}));
        assert!(!held(
            &desired,
            &owned(config(json!({"a": {"foo": "old"}})))
        ));
        assert!(!held(&desired, &config(json!({"a": {"foo": "old"}}))));
        assert!(held(&desired, &owned(config(json!({"a": {"foo": null}})))));
        assert!(!held(&desired, &owned(config(json!({"a": {}})))));

        // A chart's own null still leaves the field to the cluster.
        let chart = object(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
            "metadata": {"name": "velero", "namespace": "kube-system"},
            "spec": {"chart": "velero", "valuesContent": null},
        }));
        let mut found = chart.clone();
        found.data["spec"]["valuesContent"] = json!("a: 1\n");
        assert!(held(&chart, &found));
    }

    /// Given a `fieldsV1` of the settings manager with a key of no kind, when the plan compares
    /// the layer with the cluster, then it reports the key and does not count it as no match.
    #[test]
    fn a_fields_v1_key_that_does_not_parse_is_reported() {
        let config = object(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": "HelmChartConfig",
            "metadata": {"name": "velero", "namespace": "kube-system"},
            "spec": {"values": {"a": 1}},
        }));
        let mut found = config.clone();
        found.metadata.managed_fields = Some(vec![ManagedFieldsEntry {
            manager: Some(SETTINGS_FIELD_MANAGER.to_owned()),
            operation: Some("Apply".to_owned()),
            fields_v1: Some(FieldsV1(json!({"f:spec": {"f:values": {"x:a": {}}}}))),
            ..ManagedFieldsEntry::default()
        }]);
        let error = holds(&config, &found).unwrap_err();
        assert!(matches!(error, HoldsError::FieldsV1 { .. }), "{error:?}");
    }

    /// Given a cluster `HelmChartConfig` whose `spec.values` is not a mapping, when the plan
    /// compares the layer with it, then it reports the spec.
    #[test]
    fn a_spec_that_is_not_a_helm_chart_config_spec_is_reported() {
        let config = |values: Value| {
            object(json!({
                "apiVersion": "helm.cattle.io/v1", "kind": "HelmChartConfig",
                "metadata": {"name": "velero", "namespace": "kube-system"},
                "spec": {"values": values},
            }))
        };
        let error = holds(&config(json!({"a": 1})), &config(json!("text"))).unwrap_err();
        assert!(matches!(error, HoldsError::Spec { .. }), "{error}");
    }
}
