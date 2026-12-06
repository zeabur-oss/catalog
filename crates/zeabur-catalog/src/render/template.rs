//! The templates of `zeabur-catalog render`: each template rendered with its e2e values into
//! `out/<version>/templates/<id>.yaml`, checked with the lint and then with kubeconform against
//! the CRDs of only the components its e2e run installs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
use serde_json::Value;
use zeabur_catalog_engine::template;
use zeabur_catalog_format::common::Reference;
use zeabur_catalog_format::problem::{FieldPath, LintProblem, LintRule, Problem, Problems};
use zeabur_catalog_format::{Catalog, TemplateDir, order};

use crate::e2e::TemplateSmoke;
use crate::lint::{self, Subject};

/// The component an e2e run installs for a template whose `e2e.yaml` sets `s3`.
const S3_COMPONENT: &str = "seaweedfs-operator";

/// The cert-manager `ClusterIssuer` of an e2e run.
pub(crate) const CLUSTER_ISSUER: &str = "ci-selfsigned";

/// `config/e2e.yaml`: the input values every template gets when it declares the input.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedValues {
    #[serde(default)]
    template_inputs: BTreeMap<String, String>,
}

/// `templates/<id>/e2e.yaml`: whether the run starts an S3 store, the template's own input
/// values, the objects to apply before the template, and the smoke checks after it.
#[derive(Debug, Default, Deserialize)]
struct E2eValues {
    #[serde(default)]
    s3: bool,
    #[serde(default)]
    inputs: BTreeMap<String, String>,
    #[serde(default)]
    setup: String,
    #[serde(default)]
    smoke: Vec<TemplateSmoke>,
}

/// The e2e run of a template, with a placeholder S3 store.
#[derive(Debug)]
pub(crate) struct E2e {
    /// The namespace it installs into.
    pub(crate) namespace: String,
    /// The hostname of its services with domains.
    pub(crate) domain: String,
    /// The input values.
    pub(crate) inputs: BTreeMap<String, String>,
    /// The run starts an S3 store.
    pub(crate) s3: bool,
    /// Objects to apply before the template, as YAML.
    pub(crate) setup: String,
    /// The checks after install.
    pub(crate) smoke: Vec<TemplateSmoke>,
}

impl E2e {
    /// The render options of the run.
    pub(crate) fn options(&self) -> template::Options<'_> {
        template::Options {
            namespace: &self.namespace,
            domain: Some(&self.domain),
            cluster_issuer: Some(CLUSTER_ISSUER),
            inputs: &self.inputs,
        }
    }
}

/// The e2e run of the template `id`. Its input values are the values of `config/e2e.yaml` that
/// the template declares, overlaid by its own `e2e.yaml`, with `{{ .ID }}`, `{{ .S3.Endpoint }}`
/// and `{{ .S3.Bucket }}` expanded against a placeholder store.
pub(crate) fn e2e(root: &Path, id: &str, dir: &TemplateDir) -> Result<E2e, String> {
    let read = |path: PathBuf| match fs::read_to_string(&path) {
        Ok(text) => Ok(Some((path, text))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    };
    let shared: SharedValues = match read(root.join("config/e2e.yaml"))? {
        Some((path, text)) => {
            serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?
        }
        None => SharedValues::default(),
    };
    let own: E2eValues = match read(root.join("templates").join(id).join("e2e.yaml"))? {
        Some((path, text)) => {
            serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?
        }
        None => E2eValues::default(),
    };
    let mut inputs: BTreeMap<String, String> = dir
        .template
        .inputs
        .iter()
        .filter_map(|i| Some((i.name.clone(), shared.template_inputs.get(&i.name)?.clone())))
        .collect();
    inputs.extend(own.inputs);
    let field = |name: &str| -> Option<&str> {
        match name {
            ".ID" => Some(id),
            ".S3.Endpoint" => Some("https://s3.example.test"),
            ".S3.Bucket" => Some("e2e"),
            _ => None,
        }
    };
    for (name, value) in &mut inputs {
        *value = crate::e2e::expand(value, &field).map_err(|e| format!("input {name}: {e}"))?;
    }
    Ok(E2e {
        namespace: format!("templates-e2e-{id}"),
        domain: format!("{id}.example.test"),
        inputs,
        s3: own.s3,
        setup: own.setup,
        smoke: own.smoke,
    })
}

/// The components the e2e run of the template installs, in no order.
pub(super) fn installs(
    catalog: &Catalog,
    id: &str,
    dir: &TemplateDir,
    s3: bool,
) -> Result<BTreeSet<String>, String> {
    let store = Reference::Component(S3_COMPONENT.to_owned());
    let mut found = BTreeSet::new();
    for reference in dir.template.requires.iter().chain(s3.then_some(&store)) {
        let provider =
            order::provider(&catalog.components, reference, id).map_err(|e| e.to_string())?;
        let order =
            order::install_order(&catalog.components, provider).map_err(|e| e.to_string())?;
        found.extend(order.into_iter().flatten());
    }
    Ok(found)
}

/// Renders the template `id`, writes it for each of `versions`, lints it and its render with each
/// other choice of its inputs, and when the lint
/// finds nothing, checks it with kubeconform against the CRDs that `components`, rendered under
/// `out/<last version>/components`, install. It returns the problems.
pub(super) fn check(
    root: &Path,
    catalog: &Catalog,
    id: &str,
    dir: &TemplateDir,
    versions: &[String],
    out: &Path,
    cache: &super::Cache,
) -> Result<Vec<Problem>, String> {
    let mut found = Problems::new(&Path::new("templates").join(id).join("manifests.yaml"));
    let run = match e2e(root, id, dir) {
        Ok(run) => run,
        Err(message) => {
            found.push(FieldPath::root(), whole(LintRule::E2eInputs { message }));
            return Ok(found.into_vec());
        }
    };
    let published = template::publish(id, dir);
    let rendered = published
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|published| template::render(id, published, &dir.manifests, &run.options()));
    let docs = match rendered {
        Ok(docs) => docs,
        Err(e) => {
            let message = e.to_string();
            found.push(FieldPath::root(), whole(LintRule::NotRendered { message }));
            return Ok(found.into_vec());
        }
    };
    let text = yaml(&docs)?;
    let mut files = Vec::new();
    for version in versions {
        let file = out
            .join(version)
            .join("templates")
            .join(format!("{id}.yaml"));
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        fs::write(&file, &text).map_err(|e| format!("{}: {e}", file.display()))?;
        files.push((version, file));
    }
    crate::output::info(&format!("rendered template {id}"));
    let subject = Subject {
        id,
        template: &dir.template,
        namespace: &run.namespace,
    };
    let mut declared = Problems::new(&Path::new("templates").join(id).join("template.yaml"));
    super::architecture_problems(cache, &dir.template.architectures, &docs, &mut declared);
    let declared = declared.into_vec();
    let mut problems = lint::lint(&subject, &docs);
    // Each choice is a value a form offers, so the objects of each pass the lint too.
    if let Ok(published) = &published {
        for inputs in choice_inputs(dir, &run.inputs) {
            let options = template::Options {
                inputs: &inputs,
                ..run.options()
            };
            let more = match template::render(id, published, &dir.manifests, &options) {
                Ok(docs) => lint::lint(&subject, &docs),
                Err(e) => vec![whole(LintRule::NotRendered {
                    message: e.to_string(),
                })],
            };
            for problem in more {
                if !problems.contains(&problem) {
                    problems.push(problem);
                }
            }
        }
    }
    if !problems.is_empty() {
        for problem in problems {
            found.push(FieldPath::root(), problem);
        }
        return Ok([found.into_vec(), declared].concat());
    }
    let components = match installs(catalog, id, dir, run.s3) {
        Ok(components) => components,
        Err(message) => {
            found.push(FieldPath::root(), whole(LintRule::E2eInputs { message }));
            return Ok([found.into_vec(), declared].concat());
        }
    };
    let schemas = PathBuf::from(format!("{}-template-schemas", out.display())).join(id);
    if let Some(last) = versions.last() {
        let rendered = out.join(last).join("components");
        order_schemas(&rendered, &components, &schemas)?;
    }
    for (version, file) in files {
        let message = kubeconform(version, &schemas, &file)?;
        if let Some(message) = message {
            let version = version.clone();
            found.push(
                FieldPath::root(),
                whole(LintRule::Kubeconform { version, message }),
            );
        }
    }
    Ok([found.into_vec(), declared].concat())
}

/// The input values of the template for each choice that `inputs`, the values of the e2e run, do
/// not already give: `inputs` with that one value changed. An input that the run does not give
/// has its default.
fn choice_inputs(
    dir: &TemplateDir,
    inputs: &BTreeMap<String, String>,
) -> Vec<BTreeMap<String, String>> {
    let mut found = Vec::new();
    for input in &dir.template.inputs {
        let given = inputs.get(&input.name).or(input.default.as_ref());
        for choice in input.choices.iter().filter(|c| Some(&c.value) != given) {
            let mut inputs = inputs.clone();
            inputs.insert(input.name.clone(), choice.value.clone());
            found.push(inputs);
        }
    }
    found
}

/// Writes the schemas of the CRDs that `components` render under `rendered`, one directory
/// each, to `schemas`. A component that did not render adds none.
fn order_schemas(
    rendered: &Path,
    components: &BTreeSet<String>,
    schemas: &Path,
) -> Result<(), String> {
    for component in components {
        let Ok(entries) = fs::read_dir(rendered.join(component)) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
        paths.sort();
        for path in paths {
            let objects = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            super::crd_schemas(&objects, schemas)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// `rule`, broken by the template as a whole.
const fn whole(rule: LintRule) -> LintProblem {
    LintProblem {
        at: String::new(),
        rule,
    }
}

/// Checks `file` with kubeconform for `version`, with the CRD schemas under `schemas`. It
/// returns what kubeconform says when the check fails.
fn kubeconform(version: &str, schemas: &Path, file: &Path) -> Result<Option<String>, String> {
    let output = Command::new("kubeconform")
        .args(["-kubernetes-version", version, "-strict"])
        .args(["-schema-location", "default", "-schema-location"])
        .arg(format!(
            "{}/{{{{.Group}}}}/{{{{.ResourceKind}}}}_{{{{.ResourceAPIVersion}}}}.json",
            schemas.display()
        ))
        .arg(file)
        .output()
        .map_err(|e| format!("kubeconform: {e}"))?;
    if output.status.success() {
        return Ok(None);
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    Ok(Some(format!("{}{}", stdout.trim(), stderr.trim())))
}

/// The objects as a YAML stream, one JSON document each.
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
fn yaml(docs: &[Value]) -> Result<String, String> {
    let mut text = String::new();
    for doc in docs {
        text.push_str("---\n");
        text.push_str(&serde_json::to_string(doc).map_err(|e| e.to_string())?);
        text.push('\n');
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use zeabur_catalog_format::Catalog;

    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn e2e_inputs_expand_the_s3_store_and_the_id() {
        let catalog = Catalog::read(&root()).unwrap();
        let dir = &catalog.templates["dify"];
        let run = super::e2e(&root(), "dify", dir).unwrap();
        assert!(run.s3);
        assert_eq!(run.inputs["storageEndpoint"], "https://s3.example.test");
        assert_eq!(run.inputs["storageBucket"], "e2e");
        let components = super::installs(&catalog, "dify", dir, run.s3).unwrap();
        assert!(components.contains(super::S3_COMPONENT));
    }

    /// The lint renders each choice that the e2e run does not, once.
    #[test]
    fn each_other_choice_is_rendered_once() {
        let catalog = Catalog::read(&root()).unwrap();
        let dir = &catalog.templates["mariadb"];
        let choices = &dir
            .template
            .inputs
            .iter()
            .find(|i| i.name == "version")
            .unwrap()
            .choices;
        let versions = |inputs: &std::collections::BTreeMap<String, String>| {
            super::choice_inputs(dir, inputs)
                .into_iter()
                .map(|i| i["version"].clone())
                .collect::<Vec<_>>()
        };
        let mut inputs = std::collections::BTreeMap::new();
        assert_eq!(versions(&inputs), [choices[1].value.clone()]);
        inputs.insert("version".to_owned(), choices[1].value.clone());
        assert_eq!(versions(&inputs), [choices[0].value.clone()]);
        assert_eq!(
            super::choice_inputs(&catalog.templates["miniflux"], &inputs),
            Vec::<std::collections::BTreeMap<String, String>>::new()
        );
    }

    /// A template is checked against the CRDs of what its e2e run installs only, so a custom
    /// resource of a component it does not require fails kubeconform.
    #[test]
    fn a_template_sees_only_the_crds_of_what_it_installs() {
        let dir = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../out/test/template-schemas"
        ));
        for group in ["a", "b"] {
            let crd = format!(
                "apiVersion: apiextensions.k8s.io/v1\nkind: CustomResourceDefinition\nspec:\n  \
                 group: {group}.example.com\n  names: {{kind: Thing}}\n  versions:\n    - name: \
                 v1\n      schema:\n        openAPIV3Schema: {{type: object, properties: \
                 {{spec: {{type: object}}}}}}\n"
            );
            fs::create_dir_all(dir.join("rendered").join(group)).unwrap();
            fs::write(dir.join("rendered").join(group).join("crds.yaml"), crd).unwrap();
        }
        let components = std::iter::once("a".to_owned()).collect();
        let schemas = dir.join("schemas");
        let result = super::order_schemas(&dir.join("rendered"), &components, &schemas);
        let a = schemas.join("a.example.com/thing_v1.json").exists();
        let b = schemas.join("b.example.com").exists();
        fs::remove_dir_all(dir).unwrap();
        result.unwrap();
        assert!(a && !b, "a: {a}, b: {b}");
    }

    #[test]
    fn e2e_inputs_refuse_an_unknown_field() {
        let dir = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../out/test/template-e2e"
        ));
        fs::create_dir_all(dir.join("templates/app")).unwrap();
        fs::write(
            dir.join("templates/app/e2e.yaml"),
            "inputs: {a: '{{ .ID }}-x', b: '{{ .S3.SecretKey }}'}\n",
        )
        .unwrap();
        let catalog = Catalog::read(&root()).unwrap();
        let template = catalog.templates.values().next().unwrap();
        let result = super::e2e(dir, "app", template);
        fs::remove_dir_all(dir).unwrap();
        assert!(result.unwrap_err().contains(".S3.SecretKey"));
    }
}
