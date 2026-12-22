//! Select cluster trials for the smoke workflow.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde::Serialize;
use zeabur_catalog_e2e::{Subject, templates};
use zeabur_catalog_engine::template;
use zeabur_catalog_format::{Catalog, is_readme, order};

/// Trials that exercise shared catalog code and configuration.
const REPRESENTATIVES: &[&str] = &[
    "component::cert-manager",
    "component::traefik",
    "component::victoria-logs",
    "component::metrics-server",
    "component::victoria-metrics",
    "template::browserless",
];

/// Maximum estimated cost of a cluster job.
const CAP: usize = 20;

/// GitHub Actions matrix.
#[derive(Debug, Serialize)]
struct Matrix {
    /// One row for each cluster job.
    include: Vec<Row>,
}

/// The tests to run serially in one job.
#[derive(Debug, Serialize)]
struct Row {
    /// Space-separated nextest test names.
    tests: String,
}

/// A trial and its estimated installation cost.
struct Test {
    /// Its nextest name.
    name: String,
    /// The cost for grouping.
    cost: usize,
}

/// Prints the matrix for an explicit selection, a commit range, or the whole catalog.
pub(crate) fn list(root: &Path, since: Option<&str>, ids: &[String]) -> Result<(), String> {
    let catalog = Catalog::read(root).map_err(|e| e.to_string())?;
    let mut selected = BTreeSet::new();
    for id in ids {
        selected.insert(name(&catalog, id)?);
    }
    if let Some(base) = since {
        selected = if base.bytes().all(|b| b == b'0') {
            all(&catalog)
        } else {
            changed(&catalog, &diff(root, base)?)?
        };
    } else if ids.is_empty() {
        selected = all(&catalog);
    }
    let matrix = groups(tests(&catalog, selected)?);
    crate::output::print(&serde_json::to_string(&matrix).map_err(|e| e.to_string())?);
    Ok(())
}

/// Returns each path changed since the base, including both sides of renames.
fn diff(root: &Path, base: &str) -> Result<Vec<String>, String> {
    let commit = git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{base}^{{commit}}"),
        ],
    )?;
    let names = git(
        root,
        &[
            "diff",
            "--no-renames",
            "--name-only",
            "-z",
            commit.trim(),
            "HEAD",
            "--",
        ],
    )?;
    Ok(names.split_terminator('\0').map(str::to_owned).collect())
}

/// Reads Git output and attaches stderr to a failed command.
fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout).map_err(|e| e.to_string())
}

/// All the catalog's trial names.
fn all(catalog: &Catalog) -> BTreeSet<String> {
    catalog
        .components
        .keys()
        .map(|id| format!("component::{id}"))
        .chain(catalog.templates.keys().map(|id| format!("template::{id}")))
        .collect()
}

/// Resolves an ID or an explicit test name.
pub(crate) fn name(catalog: &Catalog, value: &str) -> Result<String, String> {
    let (kind, id) = value
        .split_once("::")
        .map_or((None, value), |(kind, id)| (Some(kind), id));
    if kind.is_none_or(|kind| kind == "component") && catalog.components.contains_key(id) {
        return Ok(format!("component::{id}"));
    }
    if kind.is_none_or(|kind| kind == "template") && catalog.templates.contains_key(id) {
        return Ok(format!("template::{id}"));
    }
    Err(format!("unknown catalog test {value}"))
}

/// Finds affected subjects and the subjects that install any changed component.
fn changed(catalog: &Catalog, files: &[String]) -> Result<BTreeSet<String>, String> {
    if files.iter().any(|file| file == "config/kubernetes.yaml") {
        return Ok(all(catalog));
    }
    let mut selected = BTreeSet::new();
    let mut components = BTreeSet::new();
    if files
        .iter()
        .any(|file| file == "crates/zeabur-catalog-e2e/src/s3.rs")
    {
        for id in catalog.components.keys() {
            if Subject::Component(id).uses_s3() {
                selected.insert(format!("component::{id}"));
            }
        }
        for id in catalog.templates.keys() {
            if Subject::Template(id).uses_s3() {
                selected.insert(format!("template::{id}"));
            }
        }
    }
    for file in files.iter().filter(|file| !readme(file)) {
        // A subject's Rust fixture counts as a change to the subject.
        if let Some(rest) = file.strip_prefix("crates/zeabur-catalog-e2e/src/")
            && let Some((dir, name)) = rest.split_once('/')
            && let Some(id) = name.strip_suffix(".rs")
        {
            match dir {
                "components" if catalog.components.contains_key(id) => {
                    components.insert(id);
                }
                "templates" if catalog.templates.contains_key(id) => {
                    selected.insert(format!("template::{id}"));
                }
                _ => {}
            }
        }
        if let Some((dir, rest)) = file.split_once('/')
            && let Some((id, _)) = rest.split_once('/')
        {
            match dir {
                "components" if catalog.components.contains_key(id) => {
                    components.insert(id);
                }
                "templates" if catalog.templates.contains_key(id) => {
                    selected.insert(format!("template::{id}"));
                }
                _ => {}
            }
        }
    }
    if files.iter().filter(|file| !readme(file)).any(|file| {
        [
            "crates/",
            "Cargo.",
            "flake.",
            ".config/",
            "scripts/ci/",
            "config/",
            ".github/workflows/",
        ]
        .iter()
        .any(|prefix| file.starts_with(prefix))
    }) {
        for id in REPRESENTATIVES {
            selected.insert(name(catalog, id)?);
        }
    }
    if !components.is_empty() {
        for id in catalog.components.keys() {
            let requires =
                order::install_order(&catalog.components, id).map_err(|e| e.to_string())?;
            if requires
                .into_iter()
                .flatten()
                .any(|dependency| components.contains(dependency.as_str()))
            {
                selected.insert(format!("component::{id}"));
            }
        }
        for (id, dir) in &catalog.templates {
            let requires =
                templates::install_order(&catalog.components, id, &dir.template.requires)
                    .map_err(|e| e.to_string())?;
            if requires
                .iter()
                .any(|dependency| components.contains(dependency.as_str()))
            {
                selected.insert(format!("template::{id}"));
            }
        }
    }
    Ok(selected)
}

/// Whether the changed path is a localized or English README.
fn readme(file: &str) -> bool {
    Path::new(file)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(is_readme)
}

/// Calculates cost from template services and required components.
fn tests(catalog: &Catalog, names: BTreeSet<String>) -> Result<Vec<Test>, String> {
    names
        .into_iter()
        .map(|name| {
            let cost = if let Some(id) = name.strip_prefix("template::") {
                let dir = catalog
                    .templates
                    .get(id)
                    .ok_or_else(|| format!("unknown template {id}"))?;
                let services = template::services(id, dir)
                    .map_err(|e| e.to_string())?
                    .services;
                let components =
                    templates::install_order(&catalog.components, id, &dir.template.requires)
                        .map_err(|e| e.to_string())?;
                services.len() + components.len()
            } else {
                1
            };
            Ok(Test { name, cost })
        })
        .collect()
}

/// Places expensive tests first and fills each job up to the cost limit.
fn groups(mut tests: Vec<Test>) -> Matrix {
    tests.sort_by(|a, b| b.cost.cmp(&a.cost).then_with(|| a.name.cmp(&b.name)));
    let mut groups: Vec<(usize, Vec<String>)> = Vec::new();
    for test in tests {
        if let Some((cost, names)) = groups.iter_mut().find(|(cost, _)| *cost + test.cost <= CAP) {
            *cost += test.cost;
            names.push(test.name);
        } else {
            groups.push((test.cost, vec![test.name]));
        }
    }
    Matrix {
        include: groups
            .into_iter()
            .map(|(_, names)| Row {
                tests: names.join(" "),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses the catalog graph without requiring a Git history.
    fn checkout() -> Catalog {
        Catalog::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
    }

    #[test]
    fn changes_include_dependents_and_ignore_readmes() {
        let catalog = checkout();
        let selected = changed(
            &catalog,
            &[
                "components/cloudnative-pg/component.yaml".to_owned(),
                "templates/ghost/manifests.yaml".to_owned(),
                "components/longhorn/README.zh-TW.md".to_owned(),
            ],
        )
        .unwrap();
        assert!(selected.contains("component::cloudnative-pg"));
        assert!(selected.contains("template::dify"));
        assert!(selected.contains("template::ghost"));
        assert!(!selected.contains("component::longhorn"));
        assert!(!selected.contains("component::moco"));
    }

    #[test]
    fn fixture_changes_select_their_subject() {
        let catalog = checkout();
        let selected = changed(
            &catalog,
            &[
                "crates/zeabur-catalog-e2e/src/components/cloudnative-pg.rs".to_owned(),
                "crates/zeabur-catalog-e2e/src/templates/ghost.rs".to_owned(),
            ],
        )
        .unwrap();
        assert!(selected.contains("component::cloudnative-pg"));
        assert!(selected.contains("template::dify"));
        assert!(selected.contains("template::ghost"));
    }

    #[test]
    fn changing_the_store_exercises_both_kinds_of_s3_client() {
        let selected = changed(
            &checkout(),
            &["crates/zeabur-catalog-e2e/src/s3.rs".to_owned()],
        )
        .unwrap();
        assert!(selected.contains("template::dify"));
        assert!(selected.contains("component::velero"));
        assert!(selected.contains("component::cloudnative-pg"));
        assert!(!selected.contains("component::seaweedfs-operator"));
    }

    #[test]
    fn shared_files_add_representatives_and_kubernetes_config_selects_all() {
        let catalog = checkout();
        let selected = changed(
            &catalog,
            &[
                "crates/zeabur-catalog-engine/src/plan.rs".to_owned(),
                "templates/ghost/template.yaml".to_owned(),
            ],
        )
        .unwrap();
        assert_eq!(
            selected,
            REPRESENTATIVES
                .iter()
                .copied()
                .chain(["template::ghost"])
                .map(str::to_owned)
                .collect()
        );
        let full = changed(&catalog, &["config/kubernetes.yaml".to_owned()]).unwrap();
        assert_eq!(full, all(&catalog));
        assert!(
            changed(
                &catalog,
                &[
                    "README.md".to_owned(),
                    "templates/dify/README.md".to_owned(),
                    "crates/zeabur-catalog-e2e/README.md".to_owned()
                ]
            )
            .unwrap()
            .is_empty()
        );
    }

    #[test]
    fn groups_fill_the_limit_in_a_stable_order() {
        let matrix = groups(
            [
                ("component::c", 1),
                ("template::z", 19),
                ("template::a", 19),
                ("component::b", 1),
            ]
            .map(|(name, cost)| Test {
                name: name.to_owned(),
                cost,
            })
            .into(),
        );
        assert_eq!(
            matrix
                .include
                .into_iter()
                .map(|row| row.tests)
                .collect::<Vec<_>>(),
            ["template::a component::b", "template::z component::c"],
        );
    }
}
