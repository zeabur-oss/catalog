//! `components/<id>/e2e.yaml`: the test data of a component. Only CI reads it, and the API does
//! not publish it. Its values stand for what a person sets in the person's layer, and its
//! Secrets for the Secret keys a person gives. Its smoke checks, and those of
//! `templates/<id>/e2e.yaml`, are what the Go e2e runs after install.
#![expect(
    clippy::disallowed_types,
    reason = "test values are Helm values, which are YAML of any shape"
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;
use zeabur_catalog_format::component::HelmRelease;
use zeabur_catalog_format::values::{Values, merge, release_values};

/// The fields of the S3 store that the Go e2e starts, with placeholders: nothing here connects to
/// the store.
const S3: [(&str, &str); 5] = [
    (".S3.Endpoint", "https://s3.example.test"),
    (".S3.Bucket", "e2e"),
    (".S3.AccessKey", "e2e"),
    (".S3.SecretKey", "e2e"),
    (".S3.CA", ""),
];

/// The test data of a component.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentE2e {
    /// Values merged over the values of each chart release, by release name.
    #[serde(default)]
    pub(crate) values: BTreeMap<String, Values>,
    /// The value of each Secret key, by Secret name, then key.
    #[serde(default)]
    pub(crate) secrets: BTreeMap<String, BTreeMap<String, String>>,
    /// Checks after install, which may apply objects.
    #[serde(default)]
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the Go e2e runs it; check reads it strictly only")
    )]
    pub(crate) smoke: Vec<Smoke>,
}

/// A smoke check of a component.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[expect(dead_code, reason = "the Go e2e runs it; check reads it strictly only")]
pub(crate) struct Smoke {
    /// Its name.
    pub(crate) name: String,
    /// Objects to apply first, in the namespace `catalog-smoke`.
    #[serde(default)]
    pub(crate) manifest: Option<String>,
    /// What to wait for after the objects are applied.
    pub(crate) wait: Vec<Wait>,
    /// How long to wait; 180 seconds when absent, such as `600s`.
    #[serde(default)]
    pub(crate) timeout: Option<String>,
}

/// One `kubectl wait` of a smoke check.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[expect(dead_code, reason = "the Go e2e runs it; check reads it strictly only")]
pub(crate) struct Wait {
    /// One object as `kind/name`, or a kind alone with a selector or `all`.
    pub(crate) resource: String,
    /// The namespace of the objects.
    #[serde(default)]
    pub(crate) namespace: Option<String>,
    /// The labels of the objects.
    #[serde(default)]
    pub(crate) selector: Option<BTreeMap<String, String>>,
    /// Every object of the kind.
    #[serde(default)]
    pub(crate) all: bool,
    /// What the objects reach, as a `kubectl wait --for` value; a workload without one is
    /// ready when kstatus finds it Current.
    #[serde(default)]
    pub(crate) condition: Option<String>,
}

/// A smoke check of a template, in its namespace.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[expect(dead_code, reason = "the Go e2e runs it; check reads it strictly only")]
pub(crate) struct TemplateSmoke {
    /// Its name.
    pub(crate) name: String,
    /// The object to wait for, as `kind/name`.
    pub(crate) resource: String,
    /// What it reaches, as a `kubectl wait --for` value.
    #[serde(default)]
    pub(crate) condition: Option<String>,
    /// How long to wait, such as `600s`.
    pub(crate) timeout: String,
    /// A request through a port-forward to a Service.
    #[serde(default)]
    pub(crate) http: Option<HttpCheck>,
    /// One read-only `SELECT` on a `CloudNativePG` primary or a `MariaDB`.
    #[serde(default)]
    pub(crate) sql: Option<SqlCheck>,
}

/// A request through a port-forward to a Service.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[expect(dead_code, reason = "the Go e2e runs it; check reads it strictly only")]
pub(crate) struct HttpCheck {
    /// The Service.
    pub(crate) service: String,
    /// Its port.
    pub(crate) port: u16,
    /// The path, from `/`.
    pub(crate) path: String,
    /// The method; `GET` when absent.
    #[serde(default)]
    pub(crate) method: Option<HttpMethod>,
    /// A JSON request body.
    #[serde(default)]
    pub(crate) body: Option<String>,
    /// The status it answers with.
    pub(crate) status: u16,
    /// Text the body contains.
    #[serde(default)]
    pub(crate) contains: Option<String>,
}

/// The method of an [`HttpCheck`].
#[derive(Debug, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub(crate) enum HttpMethod {
    /// `GET`.
    Get,
    /// `POST`.
    Post,
}

/// One read-only `SELECT` on a `CloudNativePG` primary, or as root on the first member of a
/// `MariaDB`. It names one of the two.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[expect(dead_code, reason = "the Go e2e runs it; check reads it strictly only")]
pub(crate) struct SqlCheck {
    /// The `CloudNativePG` cluster.
    #[serde(default)]
    pub(crate) cluster: Option<String>,
    /// The `MariaDB`.
    #[serde(default)]
    pub(crate) mariadb: Option<String>,
    /// The database.
    pub(crate) database: String,
    /// The query, which starts with `SELECT`.
    pub(crate) query: String,
    /// What it prints.
    pub(crate) expect: String,
}

impl ComponentE2e {
    /// The values CI installs `release` with: its values, then `contributed`, then the test
    /// values, as helm-controller merges a person's `HelmChartConfig` last.
    pub(crate) fn release_values(&self, release: &HelmRelease, contributed: Values) -> Values {
        let mut values = release_values(release, contributed);
        if let Some(test) = self.values.get(&release.name) {
            merge(&mut values, test.clone());
        }
        values
    }

    /// The test value of the Secret key `name`/`key`.
    pub(crate) fn secret(&self, name: &str, key: &str) -> Option<&str> {
        self.secrets.get(name)?.get(key).map(String::as_str)
    }
}

/// The test data of the component `id` in the checkout at `root`, with each `{{ .S3.<field> }}`
/// replaced by a placeholder. None when it has no `e2e.yaml`.
///
/// # Errors
///
/// The file cannot be read, is no valid test data, or names a field of no S3 store.
pub(crate) fn read(root: &Path, id: &str) -> Result<ComponentE2e, String> {
    let path = root.join("components").join(id).join("e2e.yaml");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ComponentE2e::default()),
        Err(e) => return Err(e.to_string()),
    };
    let mut e2e: ComponentE2e = serde_saphyr::from_str(&text).map_err(|e| e.to_string())?;
    let field = |name: &str| -> Option<&'static str> {
        S3.iter().find(|(f, _)| *f == name).map(|(_, v)| *v)
    };
    for values in e2e.values.values_mut() {
        for value in values.values_mut() {
            expand_value(value, &field)?;
        }
    }
    for keys in e2e.secrets.values_mut() {
        for value in keys.values_mut() {
            *value = expand(value, &field)?;
        }
    }
    Ok(e2e)
}

/// Expands every text in `value`.
fn expand_value<'a>(
    value: &mut Value,
    field: &dyn Fn(&str) -> Option<&'a str>,
) -> Result<(), String> {
    match value {
        Value::String(text) => *text = expand(text, field)?,
        Value::Array(items) => {
            for item in items {
                expand_value(item, field)?;
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                expand_value(item, field)?;
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
    Ok(())
}

/// `text` with each `{{ <field> }}` replaced by what `field` gives for it.
///
/// # Errors
///
/// A `{{` is not closed, or `field` knows no such field.
pub(crate) fn expand<'a>(
    text: &str,
    field: &dyn Fn(&str) -> Option<&'a str>,
) -> Result<String, String> {
    let mut expanded = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let (before, after) = rest.split_at(start);
        let end = after.find("}}").ok_or("{{ is not closed")?;
        let name = after.get(2..end).unwrap_or_default().trim();
        expanded.push_str(before);
        expanded.push_str(field(name).ok_or_else(|| format!("unknown field {{{{ {name} }}}}"))?);
        rest = after.get(end + 2..).unwrap_or_default();
    }
    expanded.push_str(rest);
    Ok(expanded)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use serde_json::json;
    use zeabur_catalog_format::Catalog;

    /// A checkout under `out/test` with one component's `e2e.yaml`.
    fn checkout(name: &str, e2e: &str) -> std::path::PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../out/test")
            .join(name);
        fs::create_dir_all(dir.join("components/app")).unwrap();
        fs::write(dir.join("components/app/e2e.yaml"), e2e).unwrap();
        dir
    }

    #[test]
    fn e2e_yaml_values_take_the_s3_placeholders() {
        let dir = checkout(
            "component-e2e",
            "values:\n  app:\n    store: {url: '{{ .S3.Endpoint }}/{{.S3.Bucket}}', replicas: 1}\n\
             secrets:\n  creds: {key: 'id={{ .S3.AccessKey }}'}\n",
        );
        let read = super::read(&dir, "app");
        fs::remove_dir_all(&dir).unwrap();
        let read = read.unwrap();
        assert_eq!(
            serde_json::Value::Object(read.values["app"].clone()),
            json!({"store": {"url": "https://s3.example.test/e2e", "replicas": 1}})
        );
        assert_eq!(read.secret("creds", "key"), Some("id=e2e"));
    }

    #[test]
    fn e2e_yaml_refuses_an_unknown_field() {
        let dir = checkout("component-e2e-unknown", "inputs: {bucket: b}\n");
        let unknown_key = super::read(&dir, "app").unwrap_err();
        fs::write(
            dir.join("components/app/e2e.yaml"),
            "secrets: {creds: {key: '{{ .ID }}'}}\n",
        )
        .unwrap();
        let unknown_field = super::read(&dir, "app").unwrap_err();
        fs::remove_dir_all(&dir).unwrap();
        assert!(unknown_key.contains("inputs"), "{unknown_key}");
        assert!(unknown_field.contains(".ID"), "{unknown_field}");
    }

    /// CI installs a release with the test values over its own values, as a person's layer is.
    #[test]
    fn e2e_yaml_values_go_over_the_release_values() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let catalog = Catalog::read(&root).unwrap();
        let velero = &catalog.components["velero"];
        let release = velero.release("velero").unwrap().helm().unwrap();
        let e2e = super::read(&root, "velero").unwrap();
        let values = e2e.release_values(release, zeabur_catalog_format::values::Values::new());
        let location = &values["configuration"]["backupStorageLocation"][0];
        assert_eq!(location["bucket"], "e2e");
        assert_eq!(location["config"]["s3Url"], "https://s3.example.test");
        assert_eq!(values["image"], release.values["image"]);
    }
}
