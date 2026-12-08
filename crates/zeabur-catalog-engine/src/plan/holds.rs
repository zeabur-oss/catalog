//! Whether an object on the cluster already holds what a step writes.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the spec or data of any kind a step writes, compared by shape, an untyped edge"
)]

use k8s_openapi::Resource as _;
use k8s_openapi::api::core::v1::Secret;
use kube_core::DynamicObject;
use serde_json::{Map, Value};

use crate::objects::{HelmChart, HelmChartConfig, SETTINGS_FIELD_MANAGER, SOURCE_DIGEST};

/// Whether `found` already holds what `desired` writes.
///
/// The kinds whose content a setting or a catalog release changes are compared: the `spec` of a
/// `HelmChart` or `HelmChartConfig`, and a Secret's `data`. Other kinds hold it once they exist
/// with the [`SOURCE_DIGEST`] `desired` has, so an object from another catalog file or another
/// version of the engine is written again. A step with an object that does not hold it is
/// written again.
#[must_use]
pub fn holds(desired: &DynamicObject, found: &DynamicObject) -> bool {
    let field = match desired.types.as_ref().map(|t| t.kind.as_str()) {
        // The person's layer: a key that the layer leaves out is removed.
        Some(HelmChartConfig::KIND)
            if desired
                .data
                .get("spec")
                .and_then(|s| s.get("values"))
                .is_some() =>
        {
            return layer_holds(desired, found);
        }
        Some(HelmChart::KIND | HelmChartConfig::KIND) => "spec",
        Some(Secret::KIND) => "data",
        _ => return source_digest(desired).is_none_or(|d| source_digest(found) == Some(d)),
    };
    let empty = Value::Null;
    covers(
        found.data.get(field).unwrap_or(&empty),
        desired.data.get(field).unwrap_or(&empty),
        Null::MatchesAny,
    )
}

/// Whether the cluster's `spec.values` holds the person's layer: every key of the layer, with its
/// value, and no other key that [`SETTINGS_FIELD_MANAGER`] owns. A `null` in the layer is a value
/// that removes the chart's default, so it holds only where the cluster has no other value. A key
/// that another field manager set (`kubectl`) stays after an apply that leaves it out [ssa], so it
/// does not count. An object without field managers holds only the same values.
///
/// [ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
fn layer_holds(desired: &DynamicObject, found: &DynamicObject) -> bool {
    let values = |o: &DynamicObject| {
        o.data
            .get("spec")
            .and_then(|s| s.get("values"))
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()))
    };
    let (desired_values, found_values) = (values(desired), values(found));
    let Some(entries) = found.metadata.managed_fields.as_ref() else {
        return found_values == desired_values;
    };
    if !covers(&found_values, &desired_values, Null::IsAValue) {
        return false;
    }
    let mut owned = Vec::new();
    for entry in entries
        .iter()
        .filter(|e| e.manager.as_deref() == Some(SETTINGS_FIELD_MANAGER))
    {
        if let Some(fields) = entry
            .fields_v1
            .as_ref()
            .and_then(|f| f.0.get("f:spec"))
            .and_then(|s| s.get("f:values"))
        {
            owned_paths(fields, &mut Vec::new(), &mut owned);
        }
    }
    owned.iter().all(|path| {
        path.iter()
            .try_fold(&desired_values, |v, key| v.get(key.as_str()))
            .is_some()
    })
}

/// The paths of the leaves of a `fieldsV1` set: the keys under which it lists no field.
fn owned_paths(fields: &Value, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    let children: Vec<(&str, &Value)> = fields
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| k.strip_prefix("f:").map(|k| (k, v)))
        .collect();
    if children.is_empty() {
        if !path.is_empty() {
            out.push(path.clone());
        }
        return;
    }
    for (key, child) in children {
        path.push(key.to_owned());
        owned_paths(child, path, out);
        path.pop();
    }
}

fn source_digest(object: &DynamicObject) -> Option<&String> {
    object.metadata.annotations.as_ref()?.get(SOURCE_DIGEST)
}

/// What a `null` in `desired` means to [`covers`].
#[derive(Clone, Copy)]
enum Null {
    /// An unset field: any value holds it.
    MatchesAny,
    /// A value: only a `null` or a missing field holds it.
    IsAValue,
}

/// Whether every field of `desired` is in `found` with the same value.
fn covers(found: &Value, desired: &Value, null: Null) -> bool {
    match (found, desired) {
        (Value::Object(found), Value::Object(desired)) => desired.iter().all(|(k, v)| {
            found
                .get(k)
                .map_or(matches!((v, null), (Value::Null, Null::IsAValue)), |f| {
                    covers(f, v, null)
                })
        }),
        (_, Value::Null) => matches!((found, null), (_, Null::MatchesAny) | (Value::Null, _)),
        _ => found == desired,
    }
}

#[cfg(test)]
mod tests {
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::{FieldsV1, ManagedFieldsEntry};
    use serde_json::json;

    use super::*;

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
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
        assert!(holds(&chart, &found));
        let mut changed = found.clone();
        changed.data["spec"]["version"] = json!("10.0.0");
        assert!(!holds(&chart, &changed));

        // The person's layer holds only when it is the same: a key it leaves out is removed.
        let config = object(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": "HelmChartConfig",
            "metadata": {"name": "velero", "namespace": "kube-system"},
            "spec": {"values": {"configuration": {"bucket": "backups"}, "schedules": {}}},
        }));
        let mut more = config.clone();
        more.data["spec"]["values"]["extra"] = json!(1);
        assert!(!holds(&config, &more));
        assert!(holds(&config, &config));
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
        assert!(holds(&config, &managed(ours.clone())));
        let mut stale = ours;
        stale["f:extra"] = json!({});
        assert!(!holds(&config, &managed(stale)));

        let credentials = object(json!({
            "apiVersion": "v1", "kind": "Secret",
            "metadata": {"name": "velero-credentials", "namespace": "velero"},
            "data": {"cloud": "W2RlZmF1bHRd"},
        }));
        let mut other = credentials.clone();
        other.data["data"]["cloud"] = json!("b3RoZXI=");
        assert!(!holds(&credentials, &other));
        assert!(holds(&credentials, &credentials));

        let namespace = |annotations: Value| {
            object(json!({"apiVersion": "v1", "kind": "Namespace",
                          "metadata": {"name": "velero", "annotations": annotations}}))
        };
        let digest = |d: &str| json!({SOURCE_DIGEST: d});
        assert!(holds(&namespace(json!({})), &namespace(json!({}))));
        assert!(holds(
            &namespace(digest("h1:a")),
            &namespace(digest("h1:a"))
        ));
        assert!(!holds(
            &namespace(digest("h1:a")),
            &namespace(digest("h1:b"))
        ));
    }

    /// Given a person who changes a setting to `null`, when the plan compares the layer with the
    /// cluster, then the old value does not hold it, and a `null` or a missing key does.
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
        assert!(!holds(
            &desired,
            &owned(config(json!({"a": {"foo": "old"}})))
        ));
        assert!(!holds(&desired, &config(json!({"a": {"foo": "old"}}))));
        assert!(holds(&desired, &owned(config(json!({"a": {"foo": null}})))));
        assert!(holds(&desired, &owned(config(json!({"a": {}})))));

        // A chart's own null still leaves the field to the cluster.
        let chart = object(json!({
            "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
            "metadata": {"name": "velero", "namespace": "kube-system"},
            "spec": {"chart": "velero", "valuesContent": null},
        }));
        let mut found = chart.clone();
        found.data["spec"]["valuesContent"] = json!("a: 1\n");
        assert!(holds(&chart, &found));
    }
}
