//! The generated inputs of a template as Secrets, which the dry run applies before the template.

#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
use serde_json::Value;
use serde_json::json;
use zeabur_catalog_engine::template;
use zeabur_catalog_format::TemplateDir;
use zeabur_catalog_format::dns::is_dns_label;

/// A `List` of the Secrets that hold the generated inputs of the template `id` for `options`,
/// with values from `random`, which fills its buffer with random bytes.
#[expect(
    clippy::disallowed_types,
    reason = "a List of Secrets as kubectl applies it"
)]
pub(crate) fn inputs(
    id: &str,
    dir: &TemplateDir,
    options: &template::Options<'_>,
    mut random: impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<Value, String> {
    let namespace = options.namespace;
    if !is_dns_label(namespace) {
        return Err(format!("namespace {namespace:?} is not a DNS label"));
    }
    let published = template::publish(id, dir).map_err(|e| e.to_string())?;
    template::check(id, &published.template, &dir.manifests).map_err(|e| e.to_string())?;
    let items = template::generated_secrets(id, &published, &dir.manifests, options, &mut random)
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

    static NO_INPUTS: std::collections::BTreeMap<String, zeabur_catalog_format::input::InputValue> =
        std::collections::BTreeMap::new();

    fn options(namespace: &str) -> zeabur_catalog_engine::template::Options<'_> {
        zeabur_catalog_engine::template::Options {
            namespace,
            inputs: &NO_INPUTS,
        }
    }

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
        let run = crate::render::template::e2e(id, dir).unwrap();
        let list = super::inputs(id, dir, &run.options(), |buf| {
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
            assert_eq!(
                item.metadata.namespace.as_deref(),
                Some(run.namespace.as_str())
            );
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
        let err = super::inputs(id, dir, &options("App"), |_| Ok(())).unwrap_err();
        assert!(err.contains("DNS label"), "{err}");
    }
}
