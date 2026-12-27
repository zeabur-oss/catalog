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
    use std::collections::BTreeSet;
    use std::error::Error;
    use std::fs;

    use k8s_openapi::api::apps::v1::StatefulSet;
    use serde::Deserialize;
    use zeabur_catalog_engine::{pod_security, services};
    use zeabur_catalog_format::input::Operation;
    use zeabur_catalog_format::{Catalog, Template};

    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn an_unreadable_component_is_not_a_missing_component() {
        let dir = tempfile::tempdir().unwrap();
        let rendered = dir.path();
        let components = BTreeSet::from(["demo".to_owned()]);
        let schemas = rendered.join("schemas");
        super::order_schemas(rendered, &components, &schemas).unwrap();
        fs::write(rendered.join("demo"), "not a directory").unwrap();
        let error = super::order_schemas(rendered, &components, &schemas).unwrap_err();
        assert!(error.contains("demo"), "{error}");
    }

    #[test]
    fn rendered_templates_pass_the_repository_lint_offline() -> Result<(), Box<dyn Error>> {
        let catalog = Catalog::read(&root())?;
        let mut config = super::lint::Config::read(&root(), &catalog)?;
        let mut missing = Vec::new();
        for (id, dir) in &catalog.templates {
            let run = super::e2e(id, dir)?;
            let published = super::template::publish(id, dir)?;
            let docs = super::template::render(id, &published, &dir.manifests, &run.options())?;
            let services = config.templates.remove(id).unwrap_or_default();
            let subject =
                super::Subject::new(&catalog, id, &dir.template, &run.namespace, services)?;
            assert_eq!(super::lint::lint(&subject, &docs), [], "{id}");

            let names = backup_names(&docs, &dir.template)?;
            if names.is_empty() {
                continue;
            }
            for file in fs::read_dir(root().join("templates").join(id))? {
                let file = file?;
                let name = file.file_name();
                if name.to_str().and_then(crate::api::readme_locale).is_none() {
                    continue;
                }
                let text = fs::read_to_string(file.path())?;
                for state in &names {
                    if !backup_mentions(&text, state) {
                        missing.push(format!("{id}/{}: {state}", name.display()));
                    }
                }
            }
        }
        assert!(
            missing.is_empty(),
            "Missing from backup instructions:\n{}",
            missing.join("\n")
        );
        Ok(())
    }

    fn backup_mentions(text: &str, name: &str) -> bool {
        let mut backup = false;
        for line in text.lines() {
            if line.starts_with("##") {
                backup = line.strip_prefix("### ").is_some_and(|title| {
                    let title = title.to_lowercase();
                    ["back up", "backup", "備份", "备份"]
                        .iter()
                        .any(|word| title.contains(word))
                });
            } else if backup {
                let mut words = line
                    .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_' | '.'));
                if words.any(|word| word.trim_end_matches('.') == name) {
                    return true;
                }
            }
        }
        false
    }

    #[test]
    fn a_login_hint_or_a_similar_volume_does_not_cover_a_backup() {
        let text =
            "## 開始使用\n`keys`\n### 備份前\n保留 `files-old` 和 files.db。\n### 登入\n`files`";
        assert!(backup_mentions(text, "files-old"));
        assert!(backup_mentions(text, "files.db"));
        assert!(!backup_mentions(text, "files"));
        assert!(!backup_mentions(text, "keys"));
    }

    #[expect(
        clippy::disallowed_types,
        reason = "templates render objects of any kind"
    )]
    fn backup_names(
        docs: &[super::Value],
        template: &Template,
    ) -> Result<BTreeSet<String>, Box<dyn Error>> {
        // Catalog services other than Deployments and StatefulSets are operator stores.
        let mut stores: BTreeSet<_> = services::derive(docs)
            .services
            .into_iter()
            .map(|s| s.name)
            .collect();
        let mut names = BTreeSet::new();
        for doc in docs {
            let head = crate::render::Head::of(doc);
            let name = head.metadata.name.ok_or("missing object name")?;
            if head.kind == "PersistentVolumeClaim" {
                names.insert(name);
                continue;
            }
            if matches!(head.kind.as_str(), "Deployment" | "StatefulSet") {
                stores.remove(&name);
            }
            if head.kind == "StatefulSet" {
                let set = StatefulSet::deserialize(doc)?;
                let spec = set.spec.ok_or("missing StatefulSet spec")?;
                let first = spec.ordinals.and_then(|o| o.start).unwrap_or_default();
                for claim in spec.volume_claim_templates.unwrap_or_default() {
                    let claim = claim.metadata.name.ok_or("missing claim template name")?;
                    names.insert(format!("{claim}-{name}-{first}"));
                }
            }
            let Some(pod) = pod_security::pod_template(doc)?.and_then(|p| p.spec) else {
                continue;
            };
            names.extend(
                pod.volumes
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|v| v.persistent_volume_claim.map(|p| p.claim_name)),
            );
            let containers = pod
                .init_containers
                .unwrap_or_default()
                .into_iter()
                .chain(pod.containers);
            for env in containers.flat_map(|c| c.env.unwrap_or_default()) {
                // The bucket value can be a test fixture.
                if env.name.split('_').any(|part| part == "BUCKET") {
                    names.insert(env.name);
                }
            }
        }
        names.extend(stores);
        if names.is_empty() {
            return Ok(names);
        }
        for input in &template.inputs {
            if let Some(secret) = &input.secret_ref {
                names.insert(secret.name.clone());
                continue;
            }
            // Use the form input for a Secret the installer supplies.
            let mut fields = input
                .patches
                .iter()
                .flat_map(|p| &p.patch)
                .filter_map(Operation::values_path)
                .flatten();
            if fields.any(|key| matches!(key.as_str(), "secretKeyRef" | "secretName" | "secretRef"))
            {
                names.insert(input.name.clone());
            }
        }
        Ok(names)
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
