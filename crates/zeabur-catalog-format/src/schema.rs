//! The JSON Schemas of `schema/`, generated from the types of this crate.
#![expect(
    clippy::disallowed_types,
    reason = "a JSON Schema is a document of any shape, which the generated schemas are edited as"
)]

use schemars::generate::SchemaSettings;
use schemars::transform::transform_subschemas;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde_json::{Map, Value, json};

use crate::api::{ComponentFile, Index, TemplateFile};
use crate::app::App;
use crate::component::Component;
use crate::select::SelectCase;
use crate::template::Template;

/// The address of the published schemas of v3. They name each other by relative `$ref`.
pub const BASE: &str = "https://oss-catalog.zeabur.com/v3/schema/";

/// The address of the published schemas of v4.
pub const BASE_V4: &str = "https://oss-catalog.zeabur.com/v4/schema/";

/// Each schema of `schema/`: its path there, such as `v3/component.schema.json`, and its text.
#[must_use]
pub fn schemas() -> Vec<(String, String)> {
    let v3 = [
        file::<Component>(BASE, "component.schema.json", "Component"),
        file::<Template>(BASE, "template.schema.json", "Template"),
        file::<Index>(BASE, "catalog.schema.json", "catalog.json"),
        file::<ComponentFile>(BASE, "component-file.schema.json", "components/<id>.json"),
        file::<TemplateFile>(BASE, "template-file.schema.json", "templates/<id>.json"),
        file::<SelectCase>(
            BASE,
            "select-case.schema.json",
            "A case of conformance/select/",
        ),
    ];
    let v4 = [file::<App>(BASE_V4, "app.schema.json", "App")];
    let v3 = v3
        .into_iter()
        .map(|(name, text)| (format!("v3/{name}"), text));
    let v4 = v4
        .into_iter()
        .map(|(name, text)| (format!("v4/{name}"), text));
    v3.chain(v4).collect()
}

/// The patterns that the schemas give strings.
pub(crate) mod pattern {
    /// A component or template id.
    pub(crate) const ID: &str = "^[a-z0-9]+(-[a-z0-9]+)*$";
    /// A release, health check or work name, or a capability.
    pub(crate) const NAME: &str = "^[a-z0-9-]+$";
    /// A file next to `app.yaml`, such as `manifests.yaml`.
    pub(crate) const FILE: &str = "^[a-z0-9][a-z0-9.-]*\\.yaml$";
    /// An input name.
    pub(crate) const INPUT: &str = "^[a-z][A-Za-z0-9]*$";
    /// A dotted path into Helm values, such as `service.clusterIP` or `args.0`.
    pub(crate) const VALUES_PATH: &str = "^[^.]+(\\.[^.]+)*$";
    /// One line of text.
    pub(crate) const LINE: &str = "^[^\\n]+$";
    /// A BCP 47 tag in its recommended case, such as `zh-TW`.
    pub(crate) const LOCALE: &str = "^([a-z]{2,3}(-[a-z]{3}){0,3}|[a-z]{4,8})(-[A-Z][a-z]{3})?(-([A-Z]{2}|[0-9]{3}))?(-([a-z0-9]{5,8}|[0-9][a-z0-9]{3}))*(-[a-wyz0-9](-[a-z0-9]{2,8})+)*(-x(-[a-z0-9]{1,8})+)?$";
    /// A `LicenseRef-` id of SPDX.
    pub(crate) const LICENSE_REF: &str = "^LicenseRef-[A-Za-z0-9.-]+$";
    /// A `sha256:` digest.
    pub(crate) const DIGEST: &str = "^sha256:[a-f0-9]{64}$";
    /// A manifest URL, which names its version.
    pub(crate) const VERSION_FIELD: &str = "\\{version\\}";
    /// An `https://` URL.
    pub(crate) const HTTPS: &str = "^https://";
    /// An `http://` or `https://` URL.
    pub(crate) const HTTP: &str = "^https?://";
    /// A `host:port`.
    pub(crate) const HOST_PORT: &str = "^[a-z0-9.-]+:[0-9]+$";
    /// A duration in seconds or minutes, such as `60s`.
    pub(crate) const TIMEOUT: &str = "^[1-9][0-9]*(s|m)$";
    /// An `apiVersion`: `v1`, or `<group>/<version>`.
    pub(crate) const API_VERSION: &str = "^([a-z0-9.-]+/)?v[0-9]+((alpha|beta)[0-9]+)?$";
    /// A Kubernetes kind, such as `Deployment`.
    pub(crate) const KIND: &str = "^[A-Z][A-Za-z0-9]*$";
    /// A condition type.
    pub(crate) const CONDITION_NAME: &str = "^[A-Za-z]+$";
    /// A service or `CloudNativePG` cluster name.
    pub(crate) const SERVICE: &str = "^[a-z][a-z0-9-]*$";
    /// A Secret name.
    pub(crate) const SECRET_NAME: &str = "^[a-z0-9][a-z0-9.-]*$";
    /// A Secret key.
    pub(crate) const SECRET_KEY: &str = "^[A-Za-z0-9_.-]+$";
    /// A CPU quantity, such as `50m`.
    pub(crate) const CPU: &str = "^[0-9]+(\\.[0-9]+)?m?$";
    /// A memory quantity, such as `64Mi` or `64k`. Kilo is a lowercase `k`.
    pub(crate) const MEMORY: &str = "^[1-9][0-9]*(Ki|Mi|Gi|Ti|Pi|Ei|k|M|G|T|P|E)?$";
    /// A Kubernetes quantity, such as `256Mi` or `100m`.
    pub(crate) const QUANTITY: &str =
        "^[+-]?([0-9]+(\\.[0-9]*)?|\\.[0-9]+)(([KMGTPE]i)|[numkMGTPE]|([eE][+-]?[0-9]+))?$";
    /// A Git commit.
    pub(crate) const COMMIT: &str = "^[0-9a-f]{40}$";
    /// An image by its digest: `ghcr.io/zeabur-oss/catalog-job@sha256:<hex>`.
    pub(crate) const IMAGE_DIGEST: &str = "^[^@\\s]+@sha256:[0-9a-f]{64}$";
    /// An `os/architecture`.
    pub(crate) const PLATFORM: &str = "^[a-z0-9]+/[a-z0-9]+$";
}

/// `components/<id>.json` names the schema of its declaration.
pub(crate) fn component_ref(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "$ref": "component.schema.json" })
}

/// A component id.
pub(crate) fn id(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "pattern": pattern::ID })
}

/// A capability.
pub(crate) fn name(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "pattern": pattern::NAME })
}

/// Holds the files to what the catalog's check reads: an object has no field its type does not
/// name, and a field that may be left out is not `null`.
fn closed(schema: &mut Schema) {
    if let Some(object) = schema.as_object_mut() {
        if object.get("type") == Some(&json!("object"))
            && object.contains_key("properties")
            && !object.contains_key("additionalProperties")
        {
            object.insert("additionalProperties".to_owned(), false.into());
        }
        if let Some(Value::Array(types)) = object.get_mut("type") {
            types.retain(|t| t != "null");
            if let [only] = types.as_slice() {
                let only = only.clone();
                object.insert("type".to_owned(), only);
            }
        }
        if let Some(Value::Array(any)) = object.get("anyOf")
            && let [some, none] = any.as_slice()
            && none == &json!({ "type": "null" })
            && let Value::Object(some) = some.clone()
        {
            object.remove("anyOf");
            object.extend(some);
        }
    }
    transform_subschemas(&mut closed, schema);
}

/// Writes the fields of each variant struct of an internally tagged enum into the variant's
/// schema, next to its tag, so that `additionalProperties` sees both. A struct no other schema
/// names is then dropped from `$defs`.
fn inline_variants(root: &mut Schema) {
    let Some(defs) = root.get("$defs").and_then(Value::as_object).cloned() else {
        return;
    };
    let mut inlined = Vec::new();
    for value in root.as_object_mut().into_iter().flat_map(Map::values_mut) {
        inline(value, &defs, &mut inlined);
    }
    let text = root.as_value().to_string();
    if let Some(Value::Object(defs)) = root.get_mut("$defs") {
        for name in inlined {
            if !text.contains(&format!("\"#/$defs/{name}\"")) {
                defs.remove(&name);
            }
        }
    }
}

fn inline(value: &mut Value, defs: &Map<String, Value>, inlined: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            if object.contains_key("properties")
                && let Some(Value::String(reference)) = object.get("$ref")
                && let Some(name) = reference.strip_prefix("#/$defs/")
                && let Some(Value::Object(variant)) = defs.get(name)
            {
                let name = name.to_owned();
                object.remove("$ref");
                for key in ["properties", "required"] {
                    match (object.get_mut(key), variant.get(key)) {
                        (Some(Value::Object(ours)), Some(Value::Object(theirs))) => {
                            ours.extend(theirs.clone());
                        }
                        (Some(Value::Array(ours)), Some(Value::Array(theirs))) => {
                            ours.extend(theirs.iter().cloned());
                        }
                        (None, Some(theirs)) => {
                            object.insert(key.to_owned(), theirs.clone());
                        }
                        _ => {}
                    }
                }
                inlined.push(name);
            }
            for v in object.values_mut() {
                inline(v, defs, inlined);
            }
        }
        Value::Array(items) => {
            for v in items {
                inline(v, defs, inlined);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn file<T: JsonSchema>(base: &str, name: &'static str, title: &str) -> (&'static str, String) {
    let settings = SchemaSettings::draft2020_12();
    let mut schema = settings
        .with_transform(closed)
        .into_generator()
        .into_root_schema_for::<T>();
    inline_variants(&mut schema);
    schema.insert("$id".to_owned(), format!("{base}{name}").into());
    schema.insert("title".to_owned(), title.into());
    (name, format!("{:#}\n", schema.as_value()))
}
