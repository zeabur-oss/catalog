//! The rules for a template in this repository, on top of what rendering needs: its ID, the image
//! its version names, the choices of its inputs and what it requires.

use std::collections::BTreeSet;

use regex::Regex;
use zeabur_catalog_format::component::Release;
use zeabur_catalog_format::problem::{FieldPath, Problems, TemplateProblem};
use zeabur_catalog_format::template::Input;
use zeabur_catalog_format::{Catalog, TemplateDir, order};

use crate::check::is_id;
use crate::render::pinned;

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
    for (i, input) in template.inputs.iter().enumerate() {
        choice_problems(input, &FieldPath::root().key("inputs").index(i), found);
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

/// Adds the problems of the choices of `input`, at `at`: each value is unique and matches the
/// pattern, and the default is one of them, so a form shows it as chosen.
fn choice_problems(input: &Input, at: &FieldPath, found: &mut Problems) {
    if input.choices.is_empty() {
        return;
    }
    // The engine's check reports a pattern that does not compile.
    let pattern = Regex::new(&format!(r"\A(?:{})\z", input.validation.pattern)).ok();
    let mut values = BTreeSet::new();
    for (j, choice) in input.choices.iter().enumerate() {
        let at = at.clone().key("choices").index(j).key("value");
        if !values.insert(choice.value.as_str()) {
            found.push(at.clone(), TemplateProblem::ChoiceTwice);
        }
        if pattern.as_ref().is_some_and(|p| !p.is_match(&choice.value)) {
            found.push(at, TemplateProblem::ChoicePattern);
        }
    }
    if !input.default.as_deref().is_some_and(|d| values.contains(d)) {
        found.push(
            at.clone().key("default"),
            TemplateProblem::DefaultNotAChoice,
        );
    }
}

/// The text that pins the images of a template: its manifests, and the default of each input with
/// choices, which the manifests substitute.
fn pinned_text(dir: &TemplateDir) -> String {
    let mut text = dir.manifests.clone();
    for input in dir.template.inputs.iter().filter(|i| !i.choices.is_empty()) {
        if let Some(default) = &input.default {
            text.push('\n');
            text.push_str(default);
        }
    }
    text
}

/// Checks that `metadata.version` names, on the line above it, an image of the manifests pinned at
/// that tag with a digest, so that Renovate moves the version with the image. `manifests` is the
/// [`pinned_text`] of the template, so the default of an input with choices counts.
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
    // An escaped literal compiles; were it not to, the version would not count as pinned.
    let pinned = Regex::new(&format!(
        r#"(^|[\s"']){}"#,
        regex::escape(&format!("{image}:{version}@sha256:"))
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
            i.name == "version" && i.default.as_deref() == Some(&dir.template.metadata.version)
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
    fn the_version_is_the_pinned_tag_of_the_named_image() {
        let pinned = "image: ghcr.io/a/b:1.2@sha256:00";
        let not_pinned = Err(TemplateProblem::VersionNotPinned {
            image: "ghcr.io/a/b".to_owned(),
        });
        assert_eq!(version(TEXT, pinned, "1.2"), Ok(()));
        assert_eq!(version(TEXT, "image: ghcr.io/a/b:1.2", "1.2"), not_pinned);
        assert_eq!(
            version(TEXT, "image: ghcr.io/a/bc:1.2@sha256:00", "1.2"),
            not_pinned
        );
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
        dir.template.metadata.version = "18".to_owned();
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
    fn choices_are_unique_match_the_pattern_and_hold_the_default() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let catalog = Catalog::read(root).unwrap();
        let mut dir = catalog.templates["mariadb"].clone();
        let text = std::fs::read_to_string(root.join("templates/mariadb/template.yaml")).unwrap();
        let found = |dir: &TemplateDir| {
            let mut found = Problems::new(Path::new("template.yaml"));
            problems(&catalog, "mariadb", dir, &text, &mut found);
            found
                .into_vec()
                .into_iter()
                .map(|p| (p.at, p.kind))
                .collect::<Vec<_>>()
        };
        let kind = |p: TemplateProblem| ProblemKind::from(p);
        // The version is pinned by the default of the input, not by the manifests.
        assert_eq!(found(&dir), []);

        let i = dir
            .template
            .inputs
            .iter()
            .position(|i| i.name == "version")
            .unwrap();
        let input = FieldPath::root().key("inputs").index(i);
        let value = |j: usize| input.clone().key("choices").index(j).key("value");
        let first = dir.template.inputs[i].choices[0].value.clone();
        dir.template.inputs[i].choices[1].value = first;
        assert_eq!(
            found(&dir),
            [(value(1), kind(TemplateProblem::ChoiceTwice))]
        );

        dir.template.inputs[i].choices[1].value = "docker.io/mariadb:10.6".to_owned();
        assert_eq!(
            found(&dir),
            [(value(1), kind(TemplateProblem::ChoicePattern))]
        );

        dir.template.inputs[i].choices.remove(0);
        dir.template.inputs[i].choices[0].value = catalog.templates["mariadb"].template.inputs[i]
            .choices[1]
            .value
            .clone();
        assert_eq!(
            found(&dir),
            [(
                input.key("default"),
                kind(TemplateProblem::DefaultNotAChoice)
            )]
        );
    }
}
