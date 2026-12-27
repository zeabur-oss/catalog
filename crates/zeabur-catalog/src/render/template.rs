//! The templates of `zeabur-catalog render`: each template rendered with its e2e values into
//! `out/<version>/templates/<id>.yaml`, checked with the lint and then with kubeconform against
//! the CRDs of only the components its e2e run installs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
use serde_json::Value;
pub(crate) use zeabur_catalog_e2e::templates::CLUSTER_ISSUER;
use zeabur_catalog_e2e::templates::TemplateTest;
use zeabur_catalog_e2e::{S3, templates};
use zeabur_catalog_engine::template;
use zeabur_catalog_format::input::InputValue;
use zeabur_catalog_format::order::OrderError;
use zeabur_catalog_format::problem::{FieldPath, LintProblem, LintRule, Problem, Problems};
use zeabur_catalog_format::{Catalog, TemplateDir};

use crate::lint::{self, Subject};

/// The e2e run of a template, with a placeholder S3 store.
#[derive(Debug)]
pub(crate) struct E2e {
    /// The namespace it installs into.
    pub(crate) namespace: String,
    /// The input values.
    pub(crate) inputs: BTreeMap<String, InputValue>,
    /// Test objects and additional requirements.
    pub(crate) fixture: TemplateTest,
}

impl E2e {
    /// The render options of the run.
    pub(crate) fn options(&self) -> template::Options<'_> {
        template::Options {
            namespace: &self.namespace,
            inputs: &self.inputs,
        }
    }
}

/// Template test render options with a placeholder object store.
///
/// # Errors
///
/// A test value does not fit its input.
pub(crate) fn e2e(id: &str, dir: &TemplateDir) -> Result<E2e, String> {
    let fixture = templates::test(id, &S3::placeholder());
    let inputs = fixture.inputs(
        &dir.template.inputs,
        &format!("{id}.example.test"),
        Some(CLUSTER_ISSUER),
    )?;
    Ok(E2e {
        namespace: format!("templates-e2e-{id}"),
        inputs,
        fixture,
    })
}

/// Components whose CRDs a template test can use.
pub(super) fn installs(
    catalog: &Catalog,
    id: &str,
    dir: &TemplateDir,
) -> Result<BTreeSet<String>, OrderError> {
    templates::install_order(&catalog.components, id, &dir.template.requires)
        .map(|order| order.into_iter().collect())
}

/// Renders the template `id`, writes it for each of `versions`, lints it, and when the lint
/// finds nothing, checks it with kubeconform against the schemas in `kubernetes` and the CRDs that
/// `components`, rendered under `out/<last version>/components`, install. Without `kubernetes`,
/// kubeconform does not run. It returns the problems.
pub(super) fn check(
    catalog: &Catalog,
    config: &lint::Config,
    id: &str,
    versions: &[String],
    out: &Path,
    kubernetes: Option<&Path>,
    cache: &super::Cache,
) -> Result<Vec<Problem>, String> {
    let dir = catalog
        .templates
        .get(id)
        .ok_or_else(|| format!("unknown template {id}"))?;
    let services = config.templates.get(id).cloned().unwrap_or_default();
    let mut found = Problems::new(&Path::new("templates").join(id).join("manifests.yaml"));
    let run = e2e(id, dir)?;
    let rendered = template::publish(id, dir)
        .and_then(|published| template::render(id, &published, &dir.manifests, &run.options()));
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
    let subject = Subject::new(catalog, id, &dir.template, &run.namespace, services)?;
    let mut declared = Problems::new(&Path::new("templates").join(id).join("template.yaml"));
    super::architecture_problems(cache, &dir.template.architectures, &docs, &mut declared);
    let declared = declared.into_vec();
    let problems = lint::lint(&subject, &docs);
    if !problems.is_empty() {
        for problem in problems {
            found.push(FieldPath::root(), problem);
        }
        return Ok([found.into_vec(), declared].concat());
    }
    let components = match installs(catalog, id, dir) {
        Ok(components) => components,
        Err(error) => {
            found.push(
                FieldPath::root(),
                zeabur_catalog_format::problem::TemplateProblem::Requires { error },
            );
            return Ok([found.into_vec(), declared].concat());
        }
    };
    let Some(kubernetes) = kubernetes else {
        return Ok([found.into_vec(), declared].concat());
    };
    let schemas = out.join("template-schemas").join(id);
    if let Some(last) = versions.last() {
        let rendered = out.join(last).join("components");
        order_schemas(&rendered, &components, &schemas)?;
    }
    for (version, file) in files {
        if let Err(message) = super::kubeconform(version, &schemas, kubernetes, &[], &file) {
            let version = version.clone();
            found.push(
                FieldPath::root(),
                whole(LintRule::Kubeconform { version, message }),
            );
        }
    }
    Ok([found.into_vec(), declared].concat())
}

/// Writes the schemas of the CRDs that `components` render under `rendered`, one directory
/// each, to `schemas`. A component that did not render adds none.
fn order_schemas(
    rendered: &Path,
    components: &BTreeSet<String>,
    schemas: &Path,
) -> Result<(), String> {
    for component in components {
        let dir = rendered.join(component);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        };
        let mut paths: Vec<PathBuf> = entries
            .map(|entry| entry.map(|e| e.path()))
            .collect::<Result<_, _>>()
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        paths.sort();
        for path in paths {
            let objects = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            super::documents(&objects)
                .and_then(|docs| super::crd_schemas(&docs, schemas))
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
    fn an_unreadable_component_is_not_a_missing_component() {
        let dir = tempfile::tempdir().unwrap();
        let rendered = dir.path();
        let components = std::collections::BTreeSet::from(["demo".to_owned()]);
        let schemas = rendered.join("schemas");
        super::order_schemas(rendered, &components, &schemas).unwrap();
        fs::write(rendered.join("demo"), "not a directory").unwrap();
        let error = super::order_schemas(rendered, &components, &schemas).unwrap_err();
        assert!(error.contains("demo"), "{error}");
    }

    #[test]
    fn rendered_templates_pass_the_repository_lint_offline() {
        let catalog = Catalog::read(&root()).unwrap();
        let mut config = super::lint::Config::read(&root(), &catalog).unwrap();
        for (id, dir) in &catalog.templates {
            let run = super::e2e(id, dir).unwrap();
            let published = super::template::publish(id, dir).unwrap();
            let docs =
                super::template::render(id, &published, &dir.manifests, &run.options()).unwrap();
            let services = config.templates.remove(id).unwrap_or_default();
            let subject =
                super::Subject::new(&catalog, id, &dir.template, &run.namespace, services).unwrap();
            assert_eq!(super::lint::lint(&subject, &docs), [], "{id}");
        }
    }

    #[test]
    fn a_template_can_require_a_capability() {
        let catalog = Catalog::read(&root()).unwrap();
        let mut template = catalog.templates["ghost"].template.clone();
        template.requires = vec![zeabur_catalog_format::common::Reference::Capability(
            "certificates".into(),
        )];
        let subject = super::Subject::new(
            &catalog,
            "ghost",
            &template,
            "test",
            crate::lint::Services::default(),
        )
        .unwrap();
        assert!(subject.providers.iter().any(|p| p == "cert-manager"));
    }

    #[test]
    fn e2e_inputs_use_the_placeholder_store() {
        let catalog = Catalog::read(&root()).unwrap();
        let dir = &catalog.templates["dify"];
        let run = super::e2e("dify", dir).unwrap();
        assert_eq!(
            run.inputs["storageEndpoint"].to_string(),
            "https://s3.example.test"
        );
        assert_eq!(run.inputs["storageBucket"].to_string(), "e2e");
        let components = super::installs(&catalog, "dify", dir).unwrap();
        assert!(!components.contains("seaweedfs-operator"));
        let seaweed = &catalog.templates["seaweedfs"];
        assert!(
            super::installs(&catalog, "seaweedfs", seaweed)
                .unwrap()
                .contains("seaweedfs-operator")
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
}
