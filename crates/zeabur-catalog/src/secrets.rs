//! The generated inputs of a template as Secrets, which the dry run applies before the template.

#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
use serde_json::Value;
use serde_json::json;
use zeabur_catalog_engine::dns::is_dns_label;
use zeabur_catalog_engine::template;
use zeabur_catalog_format::TemplateDir;

/// A `List` of the Secrets that hold the generated inputs of the template `id` in `namespace`,
/// with values from `random`, which fills its buffer with random bytes.
#[expect(
    clippy::disallowed_types,
    reason = "a List of Secrets as kubectl applies it"
)]
pub(crate) fn inputs(
    id: &str,
    dir: &TemplateDir,
    namespace: &str,
    mut random: impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<Value, String> {
    if !is_dns_label(namespace) {
        return Err(format!("namespace {namespace:?} is not a DNS label"));
    }
    let published = template::publish(id, dir).map_err(|e| e.to_string())?;
    template::check(id, &published.template, &dir.manifests).map_err(|e| e.to_string())?;
    let items = template::generated_secrets(id, &published, namespace, &mut random)
        .map_err(|e| e.to_string())?;
    Ok(json!({"apiVersion": "v1", "kind": "List", "items": items}))
}

/// Fills `buf` from the operating system's random source.
pub(crate) fn os_random(buf: &mut [u8]) -> Result<(), String> {
    getrandom::fill(buf).map_err(|e| format!("random bytes: {e}"))
}

#[cfg(test)]
mod tests {
    use zeabur_catalog_format::Catalog;

    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// Each generated input lands in its Secret key, encoded as the input says, and matches its
    /// pattern.
    #[test]
    fn generated_inputs_fill_their_secret_keys() {
        let catalog = Catalog::read(&root()).unwrap();
        let (id, dir) = catalog
            .templates
            .iter()
            .find(|(_, d)| d.template.inputs.iter().any(|i| i.generate.is_some()))
            .unwrap();
        let list = super::inputs(id, dir, "app", |buf| {
            buf.fill(0xAB);
            Ok(())
        })
        .unwrap();
        let items: Vec<k8s_openapi::api::core::v1::Secret> =
            serde_json::from_value(list["items"].clone()).unwrap();
        for input in dir.template.inputs.iter().filter(|i| i.generate.is_some()) {
            let secret = input.secret_ref.as_ref().unwrap();
            let item = items
                .iter()
                .find(|s| s.metadata.name.as_deref() == Some(&secret.name))
                .unwrap();
            assert_eq!(item.metadata.namespace.as_deref(), Some("app"));
            assert_eq!(
                item.metadata.labels.as_ref().unwrap()
                    [zeabur_catalog_engine::template::TEMPLATE_LABEL],
                *id
            );
            let value = &item.data.as_ref().unwrap()[&secret.key].0;
            assert!(value.starts_with(b"ab") || value.starts_with(b"q6"));
        }
    }

    #[test]
    fn inputs_refuse_a_namespace_that_is_not_a_dns_label() {
        let catalog = Catalog::read(&root()).unwrap();
        let (id, dir) = catalog.templates.iter().next().unwrap();
        let err = super::inputs(id, dir, "App", |_| Ok(())).unwrap_err();
        assert!(err.contains("DNS label"), "{err}");
    }
}
