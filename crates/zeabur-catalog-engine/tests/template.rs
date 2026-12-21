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

    use serde_json::{Value, json};
    use zeabur_catalog_engine::template::{self, Options, RenderError};
    use zeabur_catalog_format::input::Scalar;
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
                "apiVersion": "catalog.zeabur.com/v3",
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
            let case: Value = serde_saphyr::from_str(text).unwrap();
            // The other cases are for a client's API: requirements and words.
            let Some(manifests) = case["manifests"].as_str() else {
                continue;
            };
            let id = case["id"].as_str().unwrap();
            let template = complete(case["template"].clone());
            let options = &case["options"];
            let inputs: BTreeMap<String, Scalar> =
                serde_json::from_value(options["inputs"].clone()).unwrap_or_default();
            let options = Options {
                namespace: options["namespace"].as_str().unwrap(),
                inputs: &inputs,
            };
            let got = match template::render(id, &template, manifests, &options) {
                Ok(objects) => json!({"objects": objects}),
                Err(error) => json!({"error": case_error(&error)}),
            };
            let mut got = got;
            if case["want"].get("secrets").is_some() {
                let secrets =
                    template::generated_secrets(id, &template, manifests, &options, &mut |b| {
                        b.fill(0);
                        Ok(())
                    })
                    .unwrap();
                let names: Vec<_> = secrets.into_iter().map(|s| s.metadata.name).collect();
                got["secrets"] = json!(names);
            }
            assert_eq!(got, case["want"], "{name}");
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

    fn inputs(dir: &TemplateDir) -> BTreeMap<String, Scalar> {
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

    /// The objects, generated Secrets and selectors of one render, to compare two instances.
    fn instance(
        id: &str,
        dir: &TemplateDir,
        inputs: &BTreeMap<String, Scalar>,
    ) -> (Vec<String>, Vec<Value>) {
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
                Scalar::String("other".to_owned()),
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
    fn a_value_does_not_add_objects() {
        let catalog = catalog();
        let dir = &catalog.templates["miniflux"];
        let miniflux = &published("miniflux", dir);
        let mut inputs = inputs(dir);
        inputs.insert(
            "domain".to_owned(),
            Scalar::String("a.example.com'\nkind: Secret".to_owned()),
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
                port(string, replace),
                "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: app, namespace: a}\ndata: {port: '8080'}\n",
            ),
            // An input that patches nothing.
            (json!({"schema": {"type": "string"}}), CONFIG_MAP),
            // The Secret of a generated input is in the project.
            (
                json!({"generate": {"type": "random", "bytes": 32, "encoding": "hex"},
                       "secretRef": {"name": "s", "key": "k", "namespace": "other"},
                       "schema": {"type": "string"}}),
                CONFIG_MAP,
            ),
            // A list input is for apps.
            (
                port(
                    json!({"type": "array", "items": {"type": "string"}}),
                    json!({"op": "replace", "path": "/data/port", "value": "$value"}),
                ),
                CONFIG_MAP,
            ),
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

/// The checks an app's inputs and files pass.
#[cfg(test)]
mod apps {
    use std::collections::BTreeMap;

    use zeabur_catalog_engine::template;
    use zeabur_catalog_format::app::App;

    /// A cluster app with a Helm release `web` and an inline release `extra`, with `inputs`.
    fn app(inputs: &str) -> App {
        serde_saphyr::from_str(&format!(
            r"
apiVersion: catalog.zeabur.com/v4
kind: App
metadata: {{name: Web, summary: Serves., locales: {{}}, license: MIT, homepage: https://example.com}}
scope: cluster
distributions: [k3s]
kubeVersion: '>=1.30.0-0'
inputs: {inputs}
releases:
  - name: web
    type: helm
    namespace: web
    chart: web
    repo: https://example.com/charts
    version: 1.0.0
    chartDigest: sha256:0000000000000000000000000000000000000000000000000000000000000000
    values: {{deployment: {{replicas: 1}}, watch: []}}
  - {{name: extra, type: inline, namespace: web, file: extra.yaml}}
cluster: {{detection: {{helmCharts: [web]}}}}
security: {{summary: Serves., locales: {{}}}}
"
        ))
        .unwrap()
    }

    fn files() -> BTreeMap<String, String> {
        BTreeMap::from([(
            "extra.yaml".to_owned(),
            "kind: ConfigMap\nmetadata: {name: extra, namespace: web}\ndata: {mode: fast}\n"
                .to_owned(),
        )])
    }

    fn check(inputs: &str) -> Result<(), String> {
        template::check_app(&app(inputs), &files())
    }

    const LABEL: &str = "label: L, description: D, locales: {zh-TW: {label: L, description: D}}";

    #[test]
    fn a_patch_without_a_target_changes_helm_values() {
        let input = |path: &str, default: &str| {
            format!(
                "[{{name: replicas, {LABEL}, schema: {{type: integer{default}}}, patches: \
                 [{{release: web, patch: [{{op: replace, path: {path}, value: $value}}]}}]}}]"
            )
        };
        assert_eq!(
            check(&input("/deployment/replicas", ", default: 1")),
            Ok(())
        );
        assert_eq!(check(&input("/deployment/replicas", "")), Ok(()));
        assert!(
            check(&input("/deployment/replica", ""))
                .unwrap_err()
                .contains("replaces /deployment/replica of the values, which it does not hold")
        );
        assert!(
            check(&input("/deployment/replicas", ", default: 2"))
                .unwrap_err()
                .contains("its default is not what the values holds")
        );
    }

    #[test]
    fn a_patch_with_a_target_changes_an_object_of_a_file() {
        let input = |patch: &str| {
            format!("[{{name: mode, {LABEL}, schema: {{type: string}}, patches: [{patch}]}}]")
        };
        let to = |release: &str, target: &str| {
            format!(
                "{{release: {release}, {target}patch: [{{op: replace, path: /data/mode, value: $value}}]}}"
            )
        };
        assert_eq!(
            check(&input(&to(
                "extra",
                "target: {kind: ConfigMap, name: extra}, "
            ))),
            Ok(())
        );
        assert!(check(&input(&to("extra", ""))).is_err());
        assert!(
            check(&input(&to(
                "web",
                "target: {kind: ConfigMap, name: extra}, "
            )))
            .is_err()
        );
        assert!(
            check(&input(&to(
                "extra",
                "target: {kind: ConfigMap, name: other}, "
            )))
            .is_err()
        );
        assert!(check(&input(&to("gone", ""))).is_err());
    }

    #[test]
    fn a_patch_with_a_target_changes_an_object_of_a_manifest_release() {
        let mut fetched = app(
            "[{name: mode, label: L, description: D, locales: {zh-TW: {label: L, description: D}}, \
             schema: {type: string}, patches: [{release: crds, target: {kind: ConfigMap, name: c}, \
             patch: [{op: replace, path: /data/mode, value: $value}]}]}]",
        );
        fetched.releases.push(
            serde_saphyr::from_str(
                "{name: crds, type: manifest, namespace: web, version: 1.0.0, \
                 urls: ['https://example.com/{version}/crds.yaml'], urlDigests: \
                 ['sha256:0000000000000000000000000000000000000000000000000000000000000000']}",
            )
            .unwrap(),
        );
        assert_eq!(template::check_app(&fetched, &files()), Ok(()));
        let mut nested = fetched.clone();
        nested.inputs = app(
            "[{name: mode, label: L, description: D, locales: {zh-TW: {label: L, description: D}}, \
             schema: {type: string}, patches: [{release: crds, target: {kind: ConfigMap, name: c}, \
             patch: [{op: add, path: /data, value: {mode: $value}}]}]}]",
        )
        .inputs;
        assert!(template::check_app(&nested, &files()).is_err());
    }

    #[test]
    fn a_pattern_is_checked_without_a_default() {
        let input = |pattern: &str| {
            format!(
                "[{{name: mode, {LABEL}, schema: {{type: string, pattern: '{pattern}'}}, patches: \
                 [{{release: extra, target: {{kind: ConfigMap, name: extra}}, patch: \
                 [{{op: replace, path: /data/mode, value: $value}}]}}]}}]"
            )
        };
        assert_eq!(check(&input("^[a-z]+$")), Ok(()));
        assert!(check(&input("[")).is_err());
        assert!(check(&input("[a-z]+")).is_err());
    }

    #[test]
    fn a_list_input_takes_scalar_items_and_a_list_default() {
        let input = |schema: &str| {
            format!(
                "[{{name: watch, {LABEL}, schema: {schema}, patches: \
                 [{{release: web, patch: [{{op: replace, path: /watch, value: $value}}]}}]}}]"
            )
        };
        assert_eq!(
            check(&input(
                "{type: array, items: {type: string, format: namespace}, default: []}"
            )),
            Ok(())
        );
        assert!(check(&input("{type: array}")).is_err());
        assert!(
            check(&input(
                "{type: array, items: {type: integer}, default: [a]}"
            ))
            .is_err()
        );
        assert!(check(&input("{type: integer, format: namespace}")).is_err());
    }

    #[test]
    fn a_generated_input_fills_a_secret_or_patches_an_address() {
        assert_eq!(
            check(
                "[{name: address, description: D, generate: {type: clusterIP}, schema: {type: string}, \
                 patches: [{release: web, patch: [{op: add, path: /clusterIP, value: $value}]}]}, \
                 {name: key, description: D, generate: {type: random, bytes: 32, encoding: hex}, \
                 schema: {type: string}, secretRef: {name: web, key: key, namespace: web}}]"
            ),
            Ok(())
        );
        assert!(
            check(
                "[{name: key, description: D, generate: {type: random, bytes: 32, encoding: hex}, \
                 schema: {type: string}}]"
            )
            .is_err()
        );
    }

    #[test]
    fn a_project_app_file_holds_only_namespaced_objects_without_a_namespace() {
        let mut project = app("[]");
        project.scope = zeabur_catalog_format::app::Scope::Project;
        project.releases.remove(0);
        let with = |text: &str| BTreeMap::from([("extra.yaml".to_owned(), text.to_owned())]);
        assert!(template::check_app(&project, &files()).is_err());
        assert_eq!(
            template::check_app(
                &project,
                &with("kind: ConfigMap\nmetadata: {name: extra}\n")
            ),
            Ok(())
        );
        assert!(
            template::check_app(&project, &with("kind: ClusterRole\nmetadata: {name: r}\n"))
                .is_err()
        );
    }
}
