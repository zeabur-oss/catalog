//! `placement`: where the objects of a component's kinds belong in a project, so that a reader
//! shows them under the service, database or volume they serve.
//!
//! A `name` parent is an OLM spec descriptor with a selector x-descriptor: a dot-delimited path
//! and the kind the field names [olm-csv]. A `ref` parent is a field that holds an object
//! reference, as the `group`, `kind` and `name` of a Gateway API `LocalPolicyTargetReference`
//! [gep-713], or `apiVersion`, `kind` and `name` as KEDA's `scaleTargetRef`. Every parent is in
//! the object's own namespace.
//!
//! [olm-csv]: https://github.com/operator-framework/operator-lifecycle-manager/blob/master/doc/design/building-your-csv.md
//! [gep-713]: https://gateway-api.sigs.k8s.io/geps/gep-713/

use std::collections::BTreeMap;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The pattern of a field path: dot-delimited field names.
#[cfg(feature = "schema")]
const FIELD_PATH: &str = "^[A-Za-z0-9_-]+(\\.[A-Za-z0-9_-]+)*$";
/// The pattern of an `apiVersion`: `v1`, or `<group>/<version>`.
#[cfg(feature = "schema")]
const API_VERSION: &str = "^([a-z0-9.-]+/)?v[0-9]+((alpha|beta)[0-9]+)?$";
/// The pattern of a kind.
#[cfg(feature = "schema")]
const KIND: &str = "^[A-Z][A-Za-z0-9]*$";

/// Where the objects of one kind belong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    /// The kind's `apiVersion`. An object of another version does not match.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = API_VERSION)))]
    pub api_version: String,
    /// The kind.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = KIND)))]
    pub kind: String,
    /// The tab its objects show on.
    pub capability: Capability,
    /// How an object names its parent. A controller owner reference wins over it; without
    /// either, the object is not placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Parent>,
    /// Marks its objects as runs: only the newest run of a parent and kind counts toward the
    /// tab's state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Run>,
}

/// A tab of a service, database or volume. The reader owns this list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    /// Backups and restores.
    Backups,
    /// Domains and routes.
    Domains,
    /// Replica counts and autoscalers.
    Scaling,
    /// Environment variables and configuration.
    Variables,
    /// Jobs and other runs.
    Runs,
    /// A tab this reader does not know. The object is not placed by this declaration.
    #[serde(other)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Unknown,
}

/// How an object names its parent: exactly one of the fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[cfg_attr(feature = "schema", schemars(extend("minProperties" = 1, "maxProperties" = 1)))]
pub struct Parent {
    /// A field that holds the parent's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<NameField>,
    /// A field that holds an object reference to the parent.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<RefField>,
    /// The objects of one kind that the object selects; each is a parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selects: Option<Selects>,
}

/// A field that holds the parent's name, and the parent's kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NameField {
    /// The field, such as `spec.mariaDbRef.name`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = FIELD_PATH)))]
    pub path: String,
    /// The parent's `apiVersion`. A reader matches its group only.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = API_VERSION)))]
    pub api_version: String,
    /// The parent's kind.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = KIND)))]
    pub kind: String,
}

/// A field that holds an object reference: `apiVersion` or `group`, `kind` and `name`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RefField {
    /// The field, such as `spec.scaleTargetRef`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = FIELD_PATH)))]
    pub path: String,
    /// The members a reference may leave out.
    #[serde(default, skip_serializing_if = "RefDefault::is_empty")]
    pub default: RefDefault,
}

/// The members of an object reference that its CRD defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RefDefault {
    /// The `apiVersion` when the reference has neither `apiVersion` nor `group`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = API_VERSION)))]
    pub api_version: Option<String>,
    /// The kind when the reference has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = KIND)))]
    pub kind: Option<String>,
}

impl RefDefault {
    const fn is_empty(&self) -> bool {
        self.api_version.is_none() && self.kind.is_none()
    }
}

/// The objects of one kind in the object's namespace that it selects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Selects {
    /// The selected kind's `apiVersion`. A reader matches its group only.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = API_VERSION)))]
    pub api_version: String,
    /// The selected kind.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = KIND)))]
    pub kind: String,
    /// A field that holds one `LabelSelector` or a list of them. An object matches when any
    /// selector matches; an absent field or an empty list selects every object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = FIELD_PATH)))]
    pub selectors_path: Option<String>,
    /// Annotations a selected object carries with exactly these values.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub match_annotations: BTreeMap<String, String>,
}

/// Which objects of the kind are runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Run {
    /// A field that makes the object a schedule rather than a run when it is set, such as a
    /// mariadb-operator `Backup`'s `spec.schedule`. Without it every object is a run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(regex(pattern = FIELD_PATH)))]
    pub unless_set: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_keeps_a_declaration_with_a_tab_it_does_not_know() {
        let read: Placement = serde_json::from_value(serde_json::json!({
            "apiVersion": "example.com/v1",
            "kind": "Thing",
            "capability": "logs",
            "parent": {"name": {"path": "spec.target", "apiVersion": "apps/v1", "kind": "Deployment"}}
        }))
        .unwrap();
        assert_eq!(read.capability, Capability::Unknown);
    }
}
