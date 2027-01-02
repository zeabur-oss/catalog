//! The rules for a template in this repository, on top of what rendering needs: its ID, the image
//! its version names and what it requires.

use std::collections::BTreeSet;

use regex::Regex;
use zeabur_catalog_engine::{services, template};
use zeabur_catalog_format::component::Release;
use zeabur_catalog_format::input::{self, Target};
use zeabur_catalog_format::problem::{FieldPath, Problem, Problems, TemplateProblem};
use zeabur_catalog_format::{Catalog, TemplateDir, order};

use crate::check::{is_id, template_file};
use crate::render::{hedgedoc_version, pinned};

/// Adds the problems of the template `id`, whose `template.yaml` reads `text`.
pub(crate) fn problems(
    catalog: &Catalog,
    id: &str,
    dir: &TemplateDir,
    text: &str,
    found: &mut Problems,
) {
    let template = &dir.template;
    // The e2e namespace `templates-e2e-<id>` must be a DNS label.
    if !is_id(id) || id.len() > 49 {
        found.push(FieldPath::root(), TemplateProblem::Id);
    }
    if catalog.components.contains_key(id) {
        found.push(FieldPath::root(), TemplateProblem::SameIdAsComponent);
    }
    if let Err(problem) = version(text, &pinned_text(dir), &template.metadata.version)
        && !names_default_of_catalog_version(dir)
        && !names_major_of_component_dragonfly(catalog, dir)
    {
        found.push(FieldPath::root().key("metadata").key("version"), problem);
    }
    let order = template.requires.iter().try_for_each(|reference| {
        let provider = order::provider(&catalog.components, reference, id)?;
        order::install_order(&catalog.components, provider).map(drop)
    });
    if let Err(error) = order {
        let at = FieldPath::root().key("requires");
        found.push(at, TemplateProblem::Requires { error });
    }
}

/// Templates with distinct services must be able to share a namespace in either install order.
pub(crate) fn name_problems(catalog: &Catalog) -> Vec<Problem> {
    let mut apps = Vec::new();
    for (id, dir) in &catalog.templates {
        let Ok(mut objects) = template::objects(&dir.manifests) else {
            // The template check reports invalid manifests.
            continue;
        };
        let services: BTreeSet<_> = services::derive(&objects)
            .services
            .into_iter()
            .map(|s| s.name)
            .collect();
        objects.extend(input::generated_secrets(&dir.template.inputs));
        let targets: BTreeSet<_> = objects.iter().filter_map(Target::from_object).collect();
        apps.push((id, &dir.template, services, targets));
    }

    let mut problems = Vec::new();
    for (id, template, services, targets) in &apps {
        let mut found = Problems::new(&template_file(id));
        for target in targets {
            let Target { group, kind, name } = target;
            if template::name_input(template, group.as_deref(), kind, name).is_some() {
                continue;
            }
            if let Some((other, ..)) = apps.iter().find(|(other, _, names, objects)| {
                id != other && services.is_disjoint(names) && objects.contains(target)
            }) {
                found.push(
                    FieldPath::root(),
                    TemplateProblem::SharedName {
                        other: (*other).clone(),
                        object: target.clone(),
                    },
                );
            }
        }
        problems.extend(found.into_vec());
    }
    problems
}

/// The text that pins the images of a template: its manifests, and the default of each input,
/// which the manifests may substitute.
fn pinned_text(dir: &TemplateDir) -> String {
    let mut text = dir.manifests.clone();
    for input in &dir.template.inputs {
        if let Some(default) = &input.schema.default {
            text.push('\n');
            text.push_str(&default.to_string());
        }
    }
    text
}

/// Checks that `metadata.version` names, on the line above it, an image of the manifests pinned at
/// that tag with a digest, so that Renovate moves the version with the image. `HedgeDoc`'s image
/// has its tag alone ([`hedgedoc_version`]). `manifests` is the [`pinned_text`] of the template, so
/// the default of an input counts.
fn version(text: &str, manifests: &str, version: &str) -> Result<(), TemplateProblem> {
    // The pattern is a constant that compiles; were it not to, no version would match.
    let above = Regex::new(r#"(?m)^  # renovate: depName=(\S+)\n  version: "?([^"\s]+)"?$"#).ok();
    let image = above
        .and_then(|above| {
            above
                .captures(text)
                .filter(|c| c.get(2).is_some_and(|v| v.as_str() == version))
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_owned())
        })
        .ok_or(TemplateProblem::VersionWithoutImage)?;
    // An escaped literal compiles; were it not to, the version would not count as pinned. The
    // VictoriaMetrics operator takes the repository and the tag as two fields.
    let (name, tag) = (regex::escape(&image), regex::escape(version));
    let end = if hedgedoc_version(&format!("{image}:{version}")) {
        r#"(["'\s]|$)"#
    } else {
        "@sha256:"
    };
    let pinned = Regex::new(&format!(
        r#"(^|[\s"']){name}(:|["']?\n\s+tag: ["']?){tag}{end}"#
    ))
    .ok();
    if is_label_value(version) && pinned.is_some_and(|p| p.is_match(manifests)) {
        Ok(())
    } else {
        Err(TemplateProblem::VersionNotPinned { image })
    }
}

/// Whether the manifests choose their image from an image catalog, and `metadata.version` is the
/// default of the input `version`, which picks the entry. Such a template pins no image of its own:
/// the component that ships the catalog pins them all.
fn names_default_of_catalog_version(dir: &TemplateDir) -> bool {
    dir.manifests.contains("imageCatalogRef:")
        && dir.template.inputs.iter().any(|i| {
            i.name == "version"
                && i.schema
                    .default
                    .as_ref()
                    .is_some_and(|d| d.to_string() == dir.template.metadata.version)
        })
}

/// Whether the manifests run a Dragonfly and name no image, and `metadata.version` is the major
/// version of the pinned `dragonflyImage` of the `dragonfly-operator` component. The operator runs
/// that image for each Dragonfly without `spec.image`, so the component pins the image.
fn names_major_of_component_dragonfly(catalog: &Catalog, dir: &TemplateDir) -> bool {
    let names_image = dir.manifests.lines().any(|line| {
        let key = line.trim_start().trim_start_matches("- ").trim_start();
        key.starts_with("image:")
    });
    if !dir.manifests.contains("kind: Dragonfly") || names_image {
        return false;
    }
    let image = catalog
        .components
        .get("dragonfly-operator")
        .into_iter()
        .flat_map(|c| &c.releases)
        .find_map(|release| match release {
            Release::Helm(helm) => helm.values.get("dragonflyImage")?.as_str(),
            Release::Manifest(_) | Release::Inline(_) | Release::Unknown => None,
        });
    image.is_some_and(|image| {
        let tag = image
            .split_once('@')
            .map_or(image, |(named, _)| named)
            .rsplit_once(':')
            .map(|(_, tag)| tag.trim_start_matches('v'));
        let major = tag.and_then(|tag| tag.split('.').next());
        pinned(image) && major == Some(dir.template.metadata.version.as_str())
    })
}

/// Whether `value` is a Kubernetes label value [label]: at most 63 characters, alphanumerics with
/// `-`, `_` and `.` inside. Templates label every object with their version.
///
/// [label]: https://kubernetes.io/docs/concepts/overview/working-with-objects/labels/#syntax-and-character-set
fn is_label_value(value: &str) -> bool {
    let inner = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    !value.is_empty()
        && value.len() <= 63
        && value.bytes().all(inner)
        && value
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
        && value
            .bytes()
            .last()
            .is_some_and(|b| b.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use zeabur_catalog_format::problem::ProblemKind;

    use super::*;

    const TEXT: &str = "metadata:\n  # renovate: depName=ghcr.io/a/b\n  version: \"1.2\"\n";

    #[test]
    fn unrelated_apps_must_be_able_to_use_distinct_object_names() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let mut catalog = Catalog::read(root).unwrap();
        catalog
            .templates
            .retain(|id, _| matches!(id.as_str(), "searxng" | "sillytavern" | "n8n" | "n8n-queue"));
        assert_eq!(name_problems(&catalog), []);

        let app = catalog.templates.get_mut("sillytavern").unwrap();
        app.template.inputs.retain(|i| i.name != "secretName");
        app.manifests
            .push_str("\n---\napiVersion: v1\nkind: ConfigMap\nmetadata: {name: searxng}\n");
        let shared: Vec<_> = name_problems(&catalog)
            .into_iter()
            .filter(|p| p.file == Path::new("templates/sillytavern/template.yaml"))
            .map(|p| p.kind)
            .collect();
        let taken = |group: Option<&str>, kind: &str, name: &str| {
            TemplateProblem::SharedName {
                other: "searxng".to_owned(),
                object: Target {
                    group: group.map(str::to_owned),
                    kind: kind.to_owned(),
                    name: name.to_owned(),
                },
            }
            .into()
        };
        assert_eq!(
            shared,
            [
                taken(None, "ConfigMap", "searxng"),
                taken(None, "Secret", "app-secrets")
            ]
        );
    }

    #[test]
    fn the_version_is_the_pinned_tag_of_the_named_image() {
        let pinned = "image: ghcr.io/a/b:1.2@sha256:00";
        let not_pinned = Err(TemplateProblem::VersionNotPinned {
            image: "ghcr.io/a/b".to_owned(),
        });
        assert_eq!(version(TEXT, pinned, "1.2"), Ok(()));
        assert_eq!(version(TEXT, "image: ghcr.io/a/b:1.2", "1.2"), not_pinned);
        let split = "image:\n    repository: ghcr.io/a/b\n    tag: 1.2@sha256:00";
        assert_eq!(version(TEXT, split, "1.2"), Ok(()));
        assert_eq!(
            version(TEXT, "image: ghcr.io/a/bc:1.2@sha256:00", "1.2"),
            not_pinned
        );
        let hedgedoc = TEXT.replace("ghcr.io/a/b", "quay.io/hedgedoc/hedgedoc");
        let image = "image: quay.io/hedgedoc/hedgedoc:1.2\n";
        assert_eq!(version(&hedgedoc, image, "1.2"), Ok(()));
        assert!(version(&hedgedoc, "image: quay.io/hedgedoc/hedgedoc:1.2.1\n", "1.2").is_err());
        assert_eq!(
            version(TEXT, pinned, "1.3"),
            Err(TemplateProblem::VersionWithoutImage)
        );
        assert_eq!(
            version("metadata:\n  version: \"1.2\"\n", pinned, "1.2"),
            Err(TemplateProblem::VersionWithoutImage)
        );
    }

    #[test]
    fn a_catalog_template_names_the_default_of_its_version_input() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let catalog = Catalog::read(root).unwrap();
        let mut dir = catalog.templates["postgresql"].clone();
        assert!(names_default_of_catalog_version(&dir));
        dir.template.metadata.version = "17".to_owned();
        assert!(!names_default_of_catalog_version(&dir));
        dir = catalog.templates["postgresql"].clone();
        dir.manifests = dir.manifests.replace("imageCatalogRef:", "imageName:");
        assert!(!names_default_of_catalog_version(&dir));
    }

    #[test]
    fn a_dragonfly_template_names_the_major_of_the_component_image() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let catalog = Catalog::read(root).unwrap();
        let mut dir = catalog.templates["dragonfly"].clone();
        assert!(names_major_of_component_dragonfly(&catalog, &dir));
        dir.template.metadata.version = "1".to_owned();
        assert!(!names_major_of_component_dragonfly(&catalog, &dir));
        dir.template.metadata.version = "2".to_owned();
        dir.manifests = dir
            .manifests
            .replace("spec:\n", "spec:\n  image: dragonfly:v2\n");
        assert!(!names_major_of_component_dragonfly(&catalog, &dir));
    }

    #[test]
    fn a_template_needs_its_own_dns_label() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let catalog = Catalog::read(root).unwrap();
        let dir = catalog.templates["miniflux"].clone();
        let text = std::fs::read_to_string(root.join("templates/miniflux/template.yaml")).unwrap();
        let found = |id: &str, dir: &TemplateDir| {
            let mut found = Problems::new(Path::new("template.yaml"));
            problems(&catalog, id, dir, &text, &mut found);
            found
                .into_vec()
                .into_iter()
                .map(|p| (p.at, p.kind))
                .collect::<Vec<_>>()
        };
        let kind = |p: TemplateProblem| ProblemKind::from(p);
        assert_eq!(found("miniflux", &dir), []);
        assert_eq!(
            found("traefik", &dir),
            [(FieldPath::root(), kind(TemplateProblem::SameIdAsComponent))]
        );
        assert_eq!(
            found(&"a".repeat(50), &dir),
            [(FieldPath::root(), kind(TemplateProblem::Id))]
        );
    }

    #[test]
    fn the_version_is_pinned_by_the_default_of_an_input() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let catalog = Catalog::read(root).unwrap();
        let dir = &catalog.templates["mariadb"];
        let text = std::fs::read_to_string(root.join("templates/mariadb/template.yaml")).unwrap();
        let mut found = Problems::new(Path::new("template.yaml"));
        problems(&catalog, "mariadb", dir, &text, &mut found);
        assert_eq!(found.into_vec(), []);
    }
}
