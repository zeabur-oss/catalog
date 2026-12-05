//! Renders the cases of `conformance/template/` and every template of the repository.

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "the cases and the rendered objects are JSON of any shape"
    )]

    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use k8s_openapi::api::batch::v1::Job;
    use serde_json::{Value, json};
    use zeabur_catalog_engine::setup;
    use zeabur_catalog_engine::template::{self, Options, RenderError};
    use zeabur_catalog_format::template::Published;
    use zeabur_catalog_format::{Catalog, TemplateDir};

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn catalog() -> Catalog {
        Catalog::read(&root()).unwrap_or_else(|e| panic!("{e}"))
    }

    /// `file`, a template with only the fields a case reads, with the others a template file
    /// must have.
    fn complete(mut file: Value) -> Published {
        fill(
            &mut file,
            &json!({
                "apiVersion": "catalog.zeabur.com/v2",
                "kind": "Template",
                "metadata": {
                    "name": "A",
                    "version": "1",
                    "summary": "s",
                    "locales": {},
                    "license": "MIT",
                    "homepage": "https://example.com",
                    "docs": "https://example.com",
                },
                "services": [],
                "security": {"summary": "s", "risks": []},
            }),
        );
        let quantities = json!({"cpu": "10m", "memory": "16Mi"});
        let service = json!({
            "podSecurity": "restricted",
            "resources": {"requests": quantities, "limits": quantities},
        });
        for service_file in file["services"].as_array_mut().into_iter().flatten() {
            fill(service_file, &service);
        }
        // `get_mut`, not `file["inputs"]`, which would add `inputs: null` to a case without it.
        for input in file
            .get_mut("inputs")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            fill(input, &json!({"description": "d"}));
        }
        serde_json::from_value(file).unwrap()
    }

    /// Adds each key of `defaults` that `value` lacks, in nested objects too.
    fn fill(value: &mut Value, defaults: &Value) {
        let (Some(value), Some(defaults)) = (value.as_object_mut(), defaults.as_object()) else {
            return;
        };
        for (key, default) in defaults {
            match value.get_mut(key) {
                Some(existing) => fill(existing, default),
                None => {
                    value.insert(key.clone(), default.clone());
                }
            }
        }
    }

    /// The `want.error` of a case.
    fn case_error(error: &RenderError) -> Value {
        assert!(!error.is_internal(), "{error}");
        error.input().map_or_else(
            || json!({"code": error.code()}),
            |input| json!({"code": error.code(), "input": input}),
        )
    }

    /// Each file of `conformance/template/` with its text, built into the test so the test
    /// opens no path it reads from a directory listing.
    macro_rules! cases {
        ($($name:literal,)*) => {
            &[$((
                $name,
                include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../conformance/template/", $name)),
            )),*]
        };
    }

    const CASES: &[(&str, &str)] = cases![
        "generated-input.yaml",
        "invalid-cluster-issuer.yaml",
        "invalid-domain.yaml",
        "invalid-namespace.yaml",
        "missing-input.yaml",
        "needs-cluster-issuer.yaml",
        "needs-domain.yaml",
        "pattern.yaml",
        "render-default.yaml",
        "render-generated.yaml",
        "render-no-domain.yaml",
        "render.yaml",
        "requires-capability.yaml",
        "requires-component.yaml",
        "requires-discovery-failed.yaml",
        "requires-group.yaml",
        "requires-no-crds.yaml",
        "unknown-input.yaml",
        "words-each-block.yaml",
        "words-english.yaml",
        "words-locale.yaml",
    ];

    #[test]
    fn lists_every_conformance_case() {
        let mut found: Vec<String> = std::fs::read_dir(root().join("conformance/template"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        let listed: Vec<&str> = CASES.iter().map(|(name, _)| *name).collect();
        assert_eq!(found, listed, "add each case file to CASES");
    }

    #[test]
    fn renders_as_the_conformance_cases_want() {
        let mut ran = 0;
        for (name, text) in CASES {
            let case: Value = serde_saphyr::from_str(text).unwrap();
            // The other cases are for a client's API: requirements and words.
            let Some(manifests) = case["manifests"].as_str() else {
                continue;
            };
            let id = case["id"].as_str().unwrap();
            let template = complete(case["template"].clone());
            let options = &case["options"];
            let inputs: BTreeMap<String, String> =
                serde_json::from_value(options["inputs"].clone()).unwrap_or_default();
            let got = template::render(
                id,
                &template,
                manifests,
                &Options {
                    namespace: options["namespace"].as_str().unwrap(),
                    domain: options["domain"].as_str(),
                    cluster_issuer: options["clusterIssuer"].as_str(),
                    inputs: &inputs,
                },
            );
            let got = match got {
                Ok(objects) => json!({"objects": objects}),
                Err(error) => json!({"error": case_error(&error)}),
            };
            assert_eq!(got, case["want"], "{name}");
            ran += 1;
        }
        assert!(ran > 0, "no render cases");
    }

    #[test]
    fn refuses_a_default_that_does_not_match_its_pattern() {
        let template = |default: &str| {
            complete(json!({
                "inputs": [{
                    "name": "port",
                    "required": false,
                    "default": default,
                    "validation": {"pattern": "[0-9]+"},
                }],
            }))
        };
        assert!(template::check("app", &template("8080"), "").is_ok());
        assert!(template::check("app", &template(""), "").is_ok());
        assert!(matches!(
            template::check("app", &template("port"), ""),
            Err(RenderError::Broken { detail, .. }) if detail.contains("default")
        ));
    }

    /// A value for each input that a template needs and gives no default.
    const INPUTS: &[(&str, &str)] = &[
        ("adminDomain", "admin.example.com"),
        ("adminEmail", "admin@example.com"),
        ("llmBaseUrl", "https://llm.example.com/v1"),
        ("llmModel", "model"),
        ("model", "model"),
        ("ownerEmail", "owner@example.com"),
        ("providerSecret", "provider"),
        ("smtpFrom", "ghost@example.com"),
        ("smtpHost", "smtp.example.com"),
        ("smtpPort", "587"),
        ("smtpSecret", "smtp"),
        ("storageBucket", "bucket"),
        ("storageEndpoint", "https://s3.example.com"),
        ("storageRegion", "us-east-1"),
        ("storageSecret", "s3"),
    ];

    fn inputs(dir: &TemplateDir) -> BTreeMap<String, String> {
        dir.template
            .inputs
            .iter()
            .filter(|i| i.required && i.default.is_none() && i.generate.is_none())
            .map(|i| {
                let value = INPUTS
                    .iter()
                    .find(|(name, _)| *name == i.name)
                    .unwrap_or_else(|| panic!("no test value for the input {}", i.name))
                    .1;
                (i.name.clone(), value.to_owned())
            })
            .collect()
    }

    /// The template `id` of the repository as the API publishes it.
    fn published(id: &str, dir: &TemplateDir) -> Published {
        template::publish(id, dir).unwrap_or_else(|e| panic!("{id}: {e}"))
    }

    #[test]
    fn every_template_renders_into_its_namespace_with_its_labels_and_keeps_its_traffic_to_itself() {
        for (id, dir) in &catalog().templates {
            let inputs = inputs(dir);
            let template = published(id, dir);
            let options = Options {
                namespace: "shop",
                domain: Some("app.example.com"),
                cluster_issuer: Some("letsencrypt"),
                inputs: &inputs,
            };
            let objects = template::render(id, &template, &dir.manifests, &options)
                .unwrap_or_else(|e| panic!("{id}: {e}"));
            assert!(!objects.is_empty(), "{id}");
            for object in &objects {
                assert_eq!(
                    object.pointer("/metadata/namespace"),
                    Some(&Value::from("shop")),
                    "{id}: {object}"
                );
                for (key, value) in template::labels(id, &dir.template) {
                    assert_eq!(
                        object.pointer("/metadata/labels").and_then(|l| l.get(&key)),
                        Some(&Value::from(value)),
                        "{id}: {object}"
                    );
                }
                // Every NetworkPolicy selects the template's own pods, so other services of the
                // namespace keep their traffic.
                if object["kind"] == "NetworkPolicy" {
                    assert_eq!(
                        object.pointer(
                            "/spec/podSelector/matchLabels/templates.zeabur.com~1template"
                        ),
                        Some(&Value::from(id.as_str())),
                        "{id}: {object}"
                    );
                }
            }
        }
    }

    #[test]
    fn refuses_a_domain_that_ends_the_yaml_string() {
        let catalog = catalog();
        let dir = &catalog.templates["miniflux"];
        let miniflux = &published("miniflux", dir);
        let none = BTreeMap::new();
        let options = Options {
            namespace: "shop",
            domain: Some("rss.example.com"),
            cluster_issuer: Some("letsencrypt"),
            inputs: &none,
        };
        assert!(template::render("miniflux", miniflux, &dir.manifests, &options).is_ok());
        let escaping = Options {
            domain: Some("a.example.com'\nkind: Secret"),
            ..options
        };
        assert_eq!(
            template::render("miniflux", miniflux, &dir.manifests, &escaping).map_err(|e| e.code()),
            Err("invalid-domain")
        );
    }

    #[test]
    fn a_template_without_a_domain_needs_none() {
        let catalog = catalog();
        let dir = &catalog.templates["error-pages"];
        let pages = published("error-pages", dir);
        assert!(!pages.routes_domain());
        let none = BTreeMap::new();
        let options = Options {
            namespace: "shop",
            domain: None,
            cluster_issuer: None,
            inputs: &none,
        };
        let objects = template::render("error-pages", &pages, &dir.manifests, &options).unwrap();
        assert!(objects.iter().any(|o| o["kind"] == "Deployment"));
    }

    #[test]
    fn a_gated_object_waits_until_the_setup_job_is_complete() {
        let catalog = catalog();
        for (id, job) in [("ghost", "ghost-setup"), ("mattermost", "mattermost-setup")] {
            let dir = &catalog.templates[id];
            let setup = dir.template.setup.as_ref().unwrap();
            assert_eq!(setup.job, job);
            let inputs = inputs(dir);
            let options = Options {
                namespace: "shop",
                domain: Some("app.example.com"),
                cluster_issuer: Some("letsencrypt"),
                inputs: &inputs,
            };
            let objects = template::render(id, &published(id, dir), &dir.manifests, &options)
                .unwrap_or_else(|e| panic!("{id}: {e}"));
            let routes = |applied: &[&Value]| {
                applied
                    .iter()
                    .filter(|o| o["kind"] == "Ingress" || o["kind"] == "HTTPRoute")
                    .count()
            };
            let job = |status: Value| -> Job {
                serde_json::from_value(json!({"status": status})).unwrap()
            };
            let started = json!({"startTime": "2026-01-01T00:00:00Z"});
            let complete = json!({
                "startTime": "2026-01-01T00:00:00Z",
                "conditions": [{"type": "Complete", "status": "True"}],
            });
            let failed = json!({"conditions": [{"type": "Failed", "status": "True"}]});
            for before in [None, Some(job(started)), Some(job(failed))] {
                let applied = setup::apply_now(&dir.template, &objects, before.as_ref());
                assert_eq!(routes(&applied), 0, "{id}: {before:?}");
                assert_eq!(applied.len(), objects.len() - setup.gates.len(), "{id}");
                assert!(applied.iter().any(|o| o["kind"] == "Job"), "{id}");
            }
            let applied = setup::apply_now(&dir.template, &objects, Some(&job(complete)));
            assert_eq!(applied.len(), objects.len(), "{id}");
            assert!(routes(&applied) > 0, "{id}");
        }
    }

    #[test]
    fn refuses_duplicate_input_names_and_secret_keys() {
        let template = |inputs: [(&str, &str, &str); 2]| {
            let inputs: Vec<Value> = inputs
                .iter()
                .map(|(name, secret, key)| {
                    json!({
                        "name": name,
                        "generate": {"type": "random", "bytes": 32, "encoding": "base64url"},
                        "secretRef": {"name": secret, "key": key},
                        "validation": {"pattern": "x"},
                    })
                })
                .collect();
            complete(json!({ "inputs": inputs }))
        };
        let check = |inputs| template::check("t", &template(inputs), "");
        assert!(check([("a", "s", "k"), ("b", "s", "l")]).is_ok());
        assert!(check([("a", "s", "k"), ("a", "s", "l")]).is_err());
        assert!(check([("a", "s", "k"), ("b", "s", "k")]).is_err());
    }

    #[test]
    fn manifests_use_only_given_inputs_and_a_routed_domain() {
        let check = |manifests: &str, domains: bool| {
            let services = if domains {
                json!([{"name": "web", "domains": ["web"]}])
            } else {
                json!([])
            };
            let template = complete(json!({
                    "services": services,
                    "inputs": [
                        {"name": "given", "validation": {"pattern": "[a-z]+"}, "default": "abc"},
                        {
                            "name": "made",
                            "generate": {"type": "random", "bytes": 32, "encoding": "base64url"},
                            "secretRef": {"name": "s", "key": "k"},
                            "validation": {"pattern": "x"},
                        },
                    ],
            }));
            template::check("t", &template, manifests)
        };
        assert!(check("a: {{ .Inputs.given }}", false).is_ok());
        assert!(check("a: {{ .Domain }}", true).is_ok());
        for (manifests, domains) in [
            ("a: {{ .Inputs.made }}", false),
            ("a: {{ .Inputs.none }}", false),
            ("a: {{ .Domain }}", false),
        ] {
            assert!(check(manifests, domains).is_err(), "{manifests}");
        }
    }

    #[test]
    fn an_input_generates_random_values_and_its_default_matches_its_pattern() {
        let check =
            |input: Value| template::check("t", &complete(json!({ "inputs": [input] })), "");
        let ok = json!({"name": "a", "validation": {"pattern": "[a-z]+"}, "default": "abc"});
        assert!(check(ok).is_ok());
        for bad in [
            json!({"name": "a", "validation": {"pattern": "[a-z]+"}, "default": "ABC"}),
            json!({"name": "a", "validation": {"pattern": "("}}),
            json!({"name": "a", "validation": {"pattern": "x"}, "generate": {"type": "clusterIP"}}),
        ] {
            assert!(check(bad.clone()).is_err(), "{bad}");
        }
    }
}
