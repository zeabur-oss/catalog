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

    use k8s_openapi::api::core::v1::Secret;
    use serde_json::{Value, json};
    use zeabur_catalog_engine::template::{self, Options, RenderError};
    use zeabur_catalog_format::input::{InputValue, Operation, Scalar};
    use zeabur_catalog_format::template::Published;
    use zeabur_catalog_format::template_case::{RenderWant, TemplateCase};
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
                "apiVersion": "catalog.zeabur.com/v4",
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
        "invalid-namespace.yaml",
        "invalid-value-choice.yaml",
        "invalid-value-pattern.yaml",
        "invalid-value-type.yaml",
        "missing-input.yaml",
        "render-add.yaml",
        "render-default.yaml",
        "render-generated.yaml",
        "render-integer.yaml",
        "render-name.yaml",
        "render-target.yaml",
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
            let case: TemplateCase =
                serde_saphyr::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            // Requirements and words are for the client's API.
            let TemplateCase::Render {
                id,
                template,
                manifests,
                options,
                want,
                ..
            } = case
            else {
                continue;
            };
            let template = complete(json!(template));
            let options = Options {
                namespace: &options.namespace,
                inputs: &options.inputs,
            };
            let mut got = match template::render(&id, &template, &manifests, &options) {
                Ok(objects) => json!({"objects": objects}),
                Err(error) => json!({"error": case_error(&error)}),
            };
            if matches!(
                want,
                RenderWant::Objects {
                    secrets: Some(_),
                    ..
                }
            ) {
                let secrets =
                    template::generated_secrets(&id, &template, &manifests, &options, &mut |b| {
                        b.fill(0);
                        Ok(())
                    })
                    .unwrap();
                let names: Vec<_> = secrets.into_iter().map(|s| s.metadata.name).collect();
                got["secrets"] = json!(names);
            }
            assert_eq!(got, json!(want), "{name}");
            ran += 1;
        }
        assert!(ran > 0, "no render cases");
    }

    /// A value for each input that a template needs and gives no default.
    const INPUTS: &[(&str, &str)] = &[
        ("domain", "app.example.com"),
        ("clusterIssuer", "letsencrypt"),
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

    fn inputs(dir: &TemplateDir) -> BTreeMap<String, InputValue> {
        dir.template
            .inputs
            .iter()
            .filter(|i| i.required && i.generate.is_none())
            .map(|i| {
                let value = INPUTS
                    .iter()
                    .find(|(name, _)| *name == i.name)
                    .unwrap_or_else(|| panic!("no test value for the input {}", i.name))
                    .1;
                (i.name.clone(), i.schema.parse(value).unwrap())
            })
            .collect()
    }

    /// The template `id` of the repository as the API publishes it.
    fn published(id: &str, dir: &TemplateDir) -> Published {
        template::publish(id, dir).unwrap_or_else(|e| panic!("{id}: {e}"))
    }

    fn render_instance(
        id: &str,
        dir: &TemplateDir,
        inputs: &BTreeMap<String, InputValue>,
    ) -> (Vec<Value>, Vec<Secret>) {
        let template = published(id, dir);
        let options = Options {
            namespace: "shop",
            inputs,
        };
        let objects = template::render(id, &template, &dir.manifests, &options)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        let secrets =
            template::generated_secrets(id, &template, &dir.manifests, &options, &mut |b| {
                b.fill(0);
                Ok(())
            })
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        (objects, secrets)
    }

    /// The objects, generated Secrets and selectors of one render, to compare two instances.
    fn instance(
        id: &str,
        dir: &TemplateDir,
        inputs: &BTreeMap<String, InputValue>,
    ) -> (Vec<String>, Vec<Value>) {
        let (objects, secrets) = render_instance(id, dir, inputs);
        let mut names: Vec<String> = objects
            .iter()
            .map(|o| {
                format!(
                    "{} {} {}",
                    o["apiVersion"], o["kind"], o["metadata"]["name"]
                )
            })
            .collect();
        names.extend(secrets.iter().map(|s| {
            format!(
                "\"v1\" \"Secret\" {:?}",
                s.metadata.name.as_deref().unwrap_or("")
            )
        }));
        let mut selectors = Vec::new();
        for object in &objects {
            collect_selectors(object, &mut selectors);
        }
        (names, selectors)
    }

    /// Each label selector of `value` that selects some Pods, not all of them.
    fn collect_selectors(value: &Value, found: &mut Vec<Value>) {
        match value {
            Value::Object(members) => {
                for (key, member) in members {
                    let selects = matches!(key.as_str(), "selector" | "podSelector")
                        && member.as_object().is_some_and(|m| !m.is_empty());
                    if selects {
                        found.push(member.clone());
                    } else if key != "namespaceSelector" {
                        collect_selectors(member, found);
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|i| collect_selectors(i, found)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }

    #[test]
    fn finds_the_input_that_names_each_template_object() {
        for (id, dir) in &catalog().templates {
            for input in &dir.template.inputs {
                for patch in &input.patches {
                    let renames = patch.patch.iter().any(|op| {
                        matches!(op, Operation::Replace { path, .. } if path == "/metadata/name")
                    });
                    if renames {
                        let target = patch.target.as_ref().unwrap();
                        let group = target.group.as_deref();
                        assert_eq!(
                            template::name_input(&dir.template, group, &target.kind, &target.name),
                            Some(input.name.as_str()),
                            "{id}: {target}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn two_apps_in_one_project_have_distinct_objects() {
        let catalog = catalog();
        let first = &catalog.templates["searxng"];
        let first = instance("searxng", first, &inputs(first)).0;
        let second = &catalog.templates["sillytavern"];
        let mut values = inputs(second);
        let lookup = |group, kind, name| template::name_input(&second.template, group, kind, name);
        let input = lookup(None, "Secret", "app-secrets").unwrap();
        assert_eq!(input, "secretName");
        assert_eq!(lookup(Some("apps"), "Secret", "app-secrets"), None);
        assert_eq!(lookup(Some("apps"), "Deployment", "sillytavern"), None);
        values.insert(
            "domain".into(),
            Scalar::String("chat.example.com".into()).into(),
        );
        values.insert(input.into(), Scalar::String("chat.keys".into()).into());
        for object in instance("sillytavern", second, &values).0 {
            assert!(!first.contains(&object), "both apps own {object}");
        }
    }

    #[test]
    fn secret_name_moves_every_reference_and_keeps_the_keys() {
        let catalog = catalog();
        for id in [
            "cliproxyapi",
            "librechat",
            "n8n-ai-brain",
            "open-webui",
            "searxng",
            "sillytavern",
        ] {
            let dir = &catalog.templates[id];
            let mut values = inputs(dir);
            let (objects, mut expected) = render_instance(id, dir, &values);
            let before = serde_json::to_string(&objects).unwrap();
            assert!(before.contains("\"app-secrets\""), "{id}");
            let secret = expected
                .iter_mut()
                .find(|s| s.metadata.name.as_deref() == Some("app-secrets"))
                .unwrap();
            secret.metadata.name = Some("team-2.keys".into());
            values.insert(
                "secretName".into(),
                Scalar::String("team-2.keys".into()).into(),
            );
            let (after, named) = render_instance(id, dir, &values);
            assert_eq!(named, expected, "{id}");
            assert_eq!(
                serde_json::to_string(&after).unwrap(),
                before.replace("\"app-secrets\"", "\"team-2.keys\""),
                "{id}"
            );
        }
    }

    /// A template with a `name` input deploys twice into one namespace with two names: the two
    /// renders share no object, no Secret of a generated input and no selector.
    #[test]
    fn two_names_share_no_object_secret_or_selector() {
        let mut ran = 0;
        for (id, dir) in &catalog().templates {
            if !dir
                .template
                .inputs
                .iter()
                .any(|i| i.name == template::NAME_INPUT)
            {
                continue;
            }
            let first = inputs(dir);
            let mut second = first.clone();
            second.insert(
                template::NAME_INPUT.to_owned(),
                Scalar::String("other".to_owned()).into(),
            );
            let (first_names, first_selectors) = instance(id, dir, &first);
            let (second_names, second_selectors) = instance(id, dir, &second);
            for name in &second_names {
                assert!(!first_names.contains(name), "{id}: both hold {name}");
            }
            for selector in &second_selectors {
                assert!(
                    !first_selectors.contains(selector),
                    "{id}: both select {selector}"
                );
            }
            ran += 1;
        }
        assert!(ran > 0, "no template has a name input");
    }

    #[test]
    fn every_template_renders_into_its_namespace_with_its_labels_and_keeps_its_traffic_to_itself() {
        for (id, dir) in &catalog().templates {
            let inputs = inputs(dir);
            let template = published(id, dir);
            let options = Options {
                namespace: "shop",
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
                for (key, value) in template::labels(id, &dir.template, &inputs) {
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
    fn only_chosen_stores_require_a_password() {
        let catalog = catalog();
        let stores = ["victoriametrics", "victoriatraces", "victorialogs"];
        for (id, stores) in [
            ("grafana", &stores[..2]),
            ("opentelemetry-collector", &stores[..]),
        ] {
            let dir = &catalog.templates[id];
            let template = published(id, dir);
            for chosen in std::iter::once(None).chain(stores.iter().copied().map(Some)) {
                let mut inputs = inputs(dir);
                if let Some(store) = chosen {
                    inputs.insert(store.to_owned(), Scalar::String("custom".to_owned()).into());
                }
                let options = Options {
                    namespace: "shop",
                    inputs: &inputs,
                };
                let objects = template::render(id, &template, &dir.manifests, &options).unwrap();
                let files = &objects.iter().find(|o| o["kind"] == "ConfigMap").unwrap()["data"];
                let deployment = objects.iter().find(|o| o["kind"] == "Deployment").unwrap();
                let env = deployment["spec"]["template"]["spec"]["containers"][0]["env"]
                    .as_array()
                    .unwrap();
                for &store in stores {
                    let var = format!("{}_PASSWORD", store.to_ascii_uppercase());
                    let password = env.iter().find(|v| v["name"] == var).unwrap();
                    let selected = chosen == Some(store);
                    let file = &files[format!("{store}.yaml")];
                    if selected {
                        let destination = &catalog.templates[store];
                        let published = published(store, destination);
                        let port = published
                            .services
                            .first()
                            .unwrap()
                            .ports
                            .first()
                            .unwrap()
                            .port;
                        let suffix = match (id, store) {
                            ("grafana", "victoriatraces") => "/select/jaeger",
                            ("grafana", _) => "",
                            (_, "victoriametrics") => "/opentelemetry/v1/metrics",
                            (_, "victoriatraces") => "/insert/opentelemetry/v1/traces",
                            _ => "/insert/opentelemetry/v1/logs",
                        };
                        let endpoint = format!("http://custom:{port}{suffix}");
                        assert!(
                            file.as_str()
                                .unwrap()
                                .split_whitespace()
                                .any(|word| word == endpoint),
                            "{id}: {endpoint}"
                        );
                    } else if id == "grafana" {
                        assert!(file.is_null());
                    } else {
                        assert_eq!(file, "{}");
                    }
                    let name = if selected { "custom" } else { store };
                    assert_eq!(
                        password["valueFrom"]["secretKeyRef"],
                        json!({"name": format!("{name}-auth"), "key": "password", "optional": !selected}),
                        "{id}: {var} with {chosen:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_value_does_not_add_objects() {
        let catalog = catalog();
        let dir = &catalog.templates["miniflux"];
        let miniflux = &published("miniflux", dir);
        let mut inputs = inputs(dir);
        inputs.insert(
            "domain".to_owned(),
            Scalar::String("a.example.com'\nkind: Secret".to_owned()).into(),
        );
        let escaping = Options {
            namespace: "shop",
            inputs: &inputs,
        };
        assert_eq!(
            template::render("miniflux", miniflux, &dir.manifests, &escaping).map_err(|e| e.code()),
            Err("invalid-value")
        );
    }

    #[test]
    fn a_template_without_required_inputs_renders_without_values() {
        let catalog = catalog();
        let dir = &catalog.templates["error-pages"];
        let pages = published("error-pages", dir);
        let none = BTreeMap::new();
        let options = Options {
            namespace: "shop",
            inputs: &none,
        };
        let objects = template::render("error-pages", &pages, &dir.manifests, &options).unwrap();
        assert!(objects.iter().any(|o| o["kind"] == "Deployment"));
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
                        "schema": {"type": "string"},
                    })
                })
                .collect();
            complete(json!({ "inputs": inputs }))
        };
        let check = |inputs| template::check("t", &template(inputs).template, "");
        assert!(check([("a", "s", "k"), ("b", "s", "l")]).is_ok());
        assert!(check([("a", "s", "k"), ("a", "s", "l")]).is_err());
        assert!(check([("a", "s", "k"), ("b", "s", "k")]).is_err());
    }

    const CONFIG_MAP: &str =
        "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: app}\ndata: {port: '8080'}\n";

    /// Checks a template with the input `input` against [`CONFIG_MAP`] or `manifests`.
    fn check_input(mut input: Value, manifests: &str) -> Result<(), RenderError> {
        fill(&mut input, &json!({"name": "port", "required": false}));
        template::check(
            "t",
            &complete(json!({ "inputs": [input] })).template,
            manifests,
        )
    }

    fn port(schema: Value, patch: Value) -> Value {
        let object = |fields: Vec<(&str, Value)>| {
            Value::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
        };
        let target = json!({"kind": "ConfigMap", "name": "app"});
        let patches = object(vec![
            ("target", target),
            ("patch", Value::Array(vec![patch])),
        ]);
        object(vec![
            ("schema", schema),
            ("patches", Value::Array(vec![patches])),
        ])
    }

    #[test]
    fn an_input_patches_what_the_objects_hold() {
        let replace = json!({"op": "replace", "path": "/data/port", "value": "$value"});
        let string = json!({"type": "string", "pattern": "^[0-9]+$", "default": "8080"});
        assert!(check_input(port(string.clone(), replace.clone()), CONFIG_MAP).is_ok());
        let add = json!({"op": "add", "path": "/data/class", "value": "$value"});
        assert!(check_input(port(json!({"type": "string"}), add), CONFIG_MAP).is_ok());
        let url = json!({"op": "add", "path": "/data/url", "value": "https://$value"});
        assert!(check_input(port(json!({"type": "string"}), url), CONFIG_MAP).is_ok());
        let inside = json!({"op": "replace", "path": "/data/port", "value": "80$value"});
        let short = json!({"type": "string", "pattern": "^[0-9]+$", "default": "80"});
        assert!(check_input(port(short, inside), CONFIG_MAP).is_ok());
        for (input, manifests) in [
            // The default is not what the object holds.
            (
                port(json!({"type": "string", "default": "80"}), replace.clone()),
                CONFIG_MAP,
            ),
            // The object does not hold the path.
            (
                port(
                    json!({"type": "string"}),
                    json!({"op": "replace", "path": "/data/host", "value": "$value"}),
                ),
                CONFIG_MAP,
            ),
            // $value is inside a list or a mapping, not a string.
            (
                port(
                    json!({"type": "string"}),
                    json!({"op": "add", "path": "/data/urls", "value": ["https://$value"]}),
                ),
                CONFIG_MAP,
            ),
            // The default inside the string is not what the object holds.
            (
                port(
                    json!({"type": "string", "default": "80"}),
                    json!({"op": "replace", "path": "/data/port", "value": "$value0"}),
                ),
                CONFIG_MAP,
            ),
            // No object is the target.
            (
                port(string.clone(), replace.clone()),
                "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: web}\ndata: {port: '8080'}\n",
            ),
            // The installer sets the namespace.
            (
                port(string, replace.clone()),
                "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: app, namespace: a}\ndata: {port: '8080'}\n",
            ),
            // The object holds a value of another type.
            (
                port(json!({"type": "integer"}), replace.clone()),
                CONFIG_MAP,
            ),
            // A patch without a target is for a chart release.
            (
                json!({"schema": {"type": "string"}, "patches": [{"patch": [replace]}]}),
                CONFIG_MAP,
            ),
            // An input that patches nothing.
            (json!({"schema": {"type": "string"}}), CONFIG_MAP),
        ] {
            assert!(
                matches!(
                    check_input(input.clone(), manifests),
                    Err(RenderError::Broken { .. })
                ),
                "{input} {manifests}"
            );
        }
    }

    #[test]
    fn a_schema_has_an_anchored_portable_pattern_and_a_default_and_choices_that_fit_it() {
        let replace = json!({"op": "replace", "path": "/data/port", "value": "$value"});
        for schema in [
            json!({"type": "string", "pattern": "[0-9]+", "default": "8080"}),
            json!({"type": "string", "pattern": "^\\d+$", "default": "8080"}),
            json!({"type": "string", "pattern": "^[0-9]+$", "default": "port"}),
            json!({"type": "string", "enum": ["80", 443], "default": "8080"}),
            json!({"type": "integer", "default": "8080"}),
            json!({"type": "array", "default": []}),
            json!({"type": "array", "items": {"type": "string"}, "default": [1]}),
            json!({"type": "array", "items": {"type": "integer", "format": "namespace"}}),
            json!({"type": "array", "items": {"type": "string"}, "maxLength": 3}),
        ] {
            assert!(
                check_input(port(schema.clone(), replace.clone()), CONFIG_MAP).is_err(),
                "{schema}"
            );
        }
    }

    #[test]
    fn a_generated_input_makes_a_random_string_and_patches_nothing() {
        let generated = |extra: Value| {
            let mut input = json!({
                "name": "a",
                "generate": {"type": "random", "bytes": 32, "encoding": "base64url"},
                "secretRef": {"name": "s", "key": "k"},
                "schema": {"type": "string"},
            });
            fill(&mut input, &extra);
            input
        };
        let check = |input: Value| {
            template::check(
                "t",
                &complete(json!({ "inputs": [input] })).template,
                CONFIG_MAP,
            )
        };
        assert!(check(generated(json!({}))).is_ok());
        let mut other = generated(json!({}));
        other["generate"] = json!({"type": "clusterIP"});
        assert!(check(other).is_err());
        let mut patches = generated(json!({}));
        patches["patches"] = port(
            json!({}),
            json!({"op": "replace", "path": "/data/port", "value": "$value"}),
        )["patches"]
            .clone();
        assert!(check(patches).is_err());
    }

    #[test]
    fn a_group_has_inputs_and_an_input_names_a_listed_group() {
        let group =
            |name: &str| json!({"name": name, "label": "L", "description": "d", "locales": {}});
        let input = |name: &str, group: Option<&str>| {
            let mut input = port(
                json!({"type": "string"}),
                json!({"op": "replace", "path": "/data/port", "value": "$value"}),
            );
            input["name"] = json!(name);
            input["required"] = json!(false);
            if let Some(group) = group {
                input["group"] = json!(group);
            }
            input
        };
        let check = |groups: Vec<Value>, inputs: Vec<Value>| {
            let file = json!({"groups": groups, "inputs": inputs});
            template::check("t", &complete(file).template, CONFIG_MAP)
        };
        assert!(check(vec![], vec![input("a", None)]).is_ok());
        assert!(
            check(
                vec![group("mail")],
                vec![input("a", None), input("b", Some("mail"))]
            )
            .is_ok()
        );
        // An unknown group.
        assert!(check(vec![], vec![input("a", Some("mail"))]).is_err());
        // An unused group.
        assert!(check(vec![group("mail")], vec![input("a", None)]).is_err());
        // Two groups of one name.
        let both = vec![group("mail"), group("mail")];
        assert!(check(both, vec![input("a", Some("mail"))]).is_err());
        // A generated input.
        let generated = json!({
            "name": "g",
            "group": "mail",
            "generate": {"type": "random", "bytes": 32, "encoding": "base64url"},
            "secretRef": {"name": "s", "key": "k"},
            "schema": {"type": "string"},
        });
        assert!(
            check(
                vec![group("mail")],
                vec![input("a", Some("mail")), generated]
            )
            .is_err()
        );
    }
}
