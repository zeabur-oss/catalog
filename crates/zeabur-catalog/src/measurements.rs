//! Select full trials and merge their observations.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use zeabur_catalog_e2e::measurements::{self, Pins, Profile, identity, same_inputs};
use zeabur_catalog_e2e::{S3, components, templates};
use zeabur_catalog_engine::digest::source_digest;
use zeabur_catalog_format::api::{Environment, MeasurementFile, RunResult};
use zeabur_catalog_format::common::Architecture;
use zeabur_catalog_format::{Catalog, order};

use crate::e2e_list;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// A subject and the components it installs before the trial.
struct Subject<'a> {
    name: String,
    id: &'a str,
    dir: &'static str,
    architectures: &'a [Architecture],
    dependencies: BTreeMap<String, String>,
    digest: String,
}

impl Subject<'_> {
    fn path(&self, root: &Path) -> PathBuf {
        root.join(self.dir).join(format!("{}.json", self.id))
    }

    fn inputs(&self, pins: &Pins, profile: Profile, arch: &str) -> Environment {
        let mut want = pins.environment(profile, arch);
        want.source_digest = Some(self.digest.clone());
        want.dependencies.clone_from(&self.dependencies);
        want
    }

    fn runs_on(&self, catalog: &Catalog, profile: Profile, arch: Architecture) -> bool {
        let supported = |arches: &[Architecture]| arches.is_empty() || arches.contains(&arch);
        let covered = if self.dir == "templates" {
            profile.templates(arch.as_str())
        } else {
            catalog
                .components
                .get(self.id)
                .is_some_and(|component| profile.component(component))
        };
        covered
            && supported(self.architectures)
            && self.dependencies.keys().all(|id| {
                catalog
                    .components
                    .get(id)
                    .is_some_and(|component| supported(&component.architectures))
            })
    }
}

/// Resolves the graph and hashes each source directory once.
fn subjects<'a>(root: &Path, catalog: &'a Catalog) -> Result<Vec<Subject<'a>>> {
    let digests: BTreeMap<_, _> = catalog
        .components
        .keys()
        .map(|id| {
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>((
                id.as_str(),
                source_digest(&root.join("components").join(id))?,
            ))
        })
        .collect::<Result<_>>()?;
    let store = S3::placeholder();
    let subject =
        |id: &'a str, dir, prefix, architectures, order: Vec<String>, digest| -> Result<_> {
            let dependencies = order
                .into_iter()
                .filter(|dep| dep != id || dir == "templates")
                .map(|dep| {
                    let digest = digests
                        .get(dep.as_str())
                        .ok_or_else(|| format!("unknown dependency {dep}"))?;
                    Ok((dep, digest.clone()))
                })
                .collect::<Result<_>>()?;
            Ok(Subject {
                name: format!("{prefix}::{id}"),
                id,
                dir,
                architectures,
                dependencies,
                digest,
            })
        };
    let components = catalog.components.iter().map(|(id, c)| {
        let order = order::install_order(&catalog.components, id)?
            .ok_or_else(|| format!("unknown component {id}"))?;
        let digest = digests
            .get(id.as_str())
            .ok_or_else(|| format!("missing digest for {id}"))?;
        subject(
            id,
            "components",
            "component",
            &c.architectures,
            order,
            digest.clone(),
        )
    });
    let templates = catalog.templates.iter().map(|(id, t)| {
        let order = templates::test(id, &store).install_order(
            &catalog.components,
            id,
            &t.template.requires,
        )?;
        let digest = source_digest(&root.join("templates").join(id))?;
        subject(
            id,
            "templates",
            "template",
            &t.template.architectures,
            order,
            digest,
        )
    });
    components.chain(templates).collect()
}

#[derive(Serialize)]
struct Matrix {
    include: Vec<Job>,
}

#[derive(Serialize)]
struct Job {
    distribution: &'static str,
    nodes: u32,
    arch: Architecture,
    tests: String,
}

/// Prints one fresh-cluster job for each selected trial and profile.
pub(crate) fn list(root: &Path, into: &Path, distributions: &[String], ids: &[String]) -> Result {
    for name in distributions {
        if !Profile::ALL.iter().any(|profile| profile.name() == name) {
            return Err(format!("unknown distribution {name}").into());
        }
    }
    let catalog = Catalog::read(root)?;
    let pins = Pins::read(root)?;
    let subjects = subjects(root, &catalog)?;
    let selected = ids
        .iter()
        .map(|id| e2e_list::name(&catalog, id))
        .collect::<std::result::Result<BTreeSet<_>, _>>()?;
    let recorded = if selected.is_empty() {
        subjects
            .iter()
            .map(|s| Ok((s.name.as_str(), measurements::read(&s.path(into))?)))
            .collect::<Result<BTreeMap<_, _>>>()?
    } else {
        BTreeMap::new()
    };
    let mut include = Vec::new();
    for profile in Profile::ALL.into_iter().filter(|profile| {
        distributions.is_empty() || distributions.iter().any(|name| profile.name() == name)
    }) {
        for arch in Architecture::TESTED {
            let candidates: Vec<_> = subjects
                .iter()
                .filter(|s| s.runs_on(&catalog, profile, arch))
                .collect();
            for s in select(&candidates, &selected, |s| {
                let want = s.inputs(&pins, profile, arch.as_str());
                recorded
                    .get(s.name.as_str())
                    .and_then(Option::as_ref)
                    .is_none_or(|file| {
                        !file
                            .environments
                            .iter()
                            .any(|run| run.result == RunResult::Passed && same_inputs(run, &want))
                    })
            }) {
                include.push(Job {
                    distribution: profile.name(),
                    nodes: profile.nodes,
                    arch,
                    tests: s.name.clone(),
                });
            }
        }
    }
    crate::output::print(&serde_json::to_string(&Matrix { include })?);
    Ok(())
}

/// Stale components also select their dependents. Explicit names select only themselves.
fn select<'a>(
    candidates: &[&'a Subject<'a>],
    explicit: &BTreeSet<String>,
    stale: impl Fn(&Subject<'_>) -> bool,
) -> Vec<&'a Subject<'a>> {
    if !explicit.is_empty() {
        return candidates
            .iter()
            .copied()
            .filter(|s| explicit.contains(&s.name))
            .collect();
    }
    let stale: BTreeSet<_> = candidates
        .iter()
        .copied()
        .filter(|s| (s.dir == "templates" || components::measurable(s.id)) && stale(s))
        .map(|s| s.name.as_str())
        .collect();
    candidates
        .iter()
        .copied()
        .filter(|s| {
            stale.contains(s.name.as_str())
                || s.dependencies
                    .keys()
                    .any(|id| stale.contains(format!("component::{id}").as_str()))
        })
        .collect()
}

/// Reads observations before changing the destination, then drops obsolete inputs.
pub(crate) fn merge(root: &Path, into: &Path, paths: &[PathBuf]) -> Result {
    let catalog = Catalog::read(root)?;
    let pins = Pins::read(root)?;
    let subjects = subjects(root, &catalog)?;
    let mut observations = BTreeMap::<_, Vec<_>>::new();
    for path in paths {
        let files = if path.is_file() {
            vec![path.clone()]
        } else {
            json_files(path)?
        };
        for path in files {
            let file = measurements::read(&path)?
                .ok_or_else(|| format!("{} disappeared", path.display()))?;
            let (dir, id) = match (file.component, file.template) {
                (Some(id), None) => ("components", id),
                (None, Some(id)) => ("templates", id),
                _ => return Err(format!("{}: expected one subject", path.display()).into()),
            };
            let [environment] = <[_; 1]>::try_from(file.environments).map_err(|runs| {
                format!(
                    "{}: expected one environment, found {}",
                    path.display(),
                    runs.len()
                )
            })?;
            observations.entry((dir, id)).or_default().push(environment);
        }
    }
    for s in &subjects {
        let path = s.path(into);
        let incoming = observations.remove(&(s.dir, s.id.to_owned()));
        let old = measurements::read(&path)?;
        if old.is_none() && incoming.is_none() {
            continue;
        }
        let mut file = old.unwrap_or_else(|| MeasurementFile {
            component: (s.dir == "components").then(|| s.id.to_owned()),
            template: (s.dir == "templates").then(|| s.id.to_owned()),
            environments: Vec::new(),
        });
        put(&mut file.environments, incoming.into_iter().flatten());
        file.environments.retain(|run| {
            Profile::ALL
                .into_iter()
                .find(|p| p.distribution == run.distribution && p.nodes == run.nodes)
                .is_some_and(|profile| {
                    same_inputs(run, &s.inputs(&pins, profile, &run.platform.architecture))
                })
        });
        measurements::write(&path, &file)?;
    }
    for dir in ["components", "templates"] {
        match fs::read_dir(into.join(dir)) {
            Ok(entries) => {
                for entry in entries {
                    let path = entry?.path();
                    if path.is_file()
                        && json(&path)
                        && !subjects.iter().any(|s| s.path(into) == path)
                    {
                        fs::remove_file(path)?;
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Replaces only identities present in the observations, including same-day reruns.
fn put(runs: &mut Vec<Environment>, incoming: impl IntoIterator<Item = Environment>) {
    for run in incoming {
        if let Some(old) = runs.iter_mut().find(|old| identity(old) == identity(&run)) {
            *old = run;
        } else {
            runs.push(run);
        }
    }
    runs.sort_by(|a, b| identity(a).cmp(&identity(b)));
}

fn json(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "json")
}

/// Finds uploaded files whether artifacts were extracted together or into separate directories.
fn json_files(path: &Path) -> Result<Vec<PathBuf>> {
    let kind = fs::symlink_metadata(path)?.file_type();
    if kind.is_file() && json(path) {
        return Ok(vec![path.to_owned()]);
    }
    if !kind.is_dir() {
        return Ok(Vec::new());
    }
    let mut paths = fs::read_dir(path)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    let mut files = Vec::new();
    for path in paths {
        files.extend(json_files(&path)?);
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn profile(name: &str, nodes: u32) -> Profile {
        Profile::ALL
            .into_iter()
            .find(|p| p.name() == name && p.nodes == nodes)
            .unwrap()
    }

    #[test]
    fn full_profiles_follow_distribution_and_dependency_architectures() {
        let root = root();
        let mut catalog = Catalog::read(&root).unwrap();
        catalog
            .components
            .get_mut("cloudnative-pg")
            .unwrap()
            .architectures = vec![Architecture::Amd64];
        catalog.components.get_mut("traefik").unwrap().distributions =
            vec![zeabur_catalog_format::common::Distribution::K3s];
        let subjects = subjects(&root, &catalog).unwrap();
        let dify = subjects
            .iter()
            .find(|s| s.name == "template::dify")
            .unwrap();
        let traefik = subjects
            .iter()
            .find(|s| s.name == "component::traefik")
            .unwrap();
        assert!(dify.dependencies.contains_key("seaweedfs-operator"));
        assert!(dify.runs_on(&catalog, profile("kind", 1), Architecture::Amd64));
        assert!(!dify.runs_on(&catalog, profile("kind", 3), Architecture::Amd64));
        assert!(!dify.runs_on(&catalog, profile("kind", 1), Architecture::Arm64));
        assert!(!dify.runs_on(&catalog, profile("k3s", 1), Architecture::Amd64));
        assert!(traefik.runs_on(&catalog, profile("k3s", 1), Architecture::Amd64));
        assert!(!traefik.runs_on(&catalog, profile("kubesolo", 1), Architecture::Amd64));
        let ghost = subjects
            .iter()
            .find(|s| s.name == "template::ghost")
            .unwrap();
        assert!(ghost.runs_on(&catalog, profile("kind", 1), Architecture::Amd64));

        catalog
            .components
            .get_mut("cloudnative-pg")
            .unwrap()
            .architectures = vec![Architecture::Arm64];
        let subjects = super::subjects(&root, &catalog).unwrap();
        let dify = subjects
            .iter()
            .find(|s| s.name == "template::dify")
            .unwrap();
        assert!(!dify.runs_on(&catalog, profile("kind", 1), Architecture::Amd64));
    }

    #[test]
    fn selection_propagates_staleness_but_keeps_explicit_names_exact() {
        let root = root();
        let catalog = Catalog::read(&root).unwrap();
        let subjects = subjects(&root, &catalog).unwrap();
        let candidates: Vec<_> = subjects.iter().collect();
        let stale = select(&candidates, &BTreeSet::new(), |s| {
            matches!(s.id, "cloudnative-pg" | "tailscale-operator")
        });
        let names: BTreeSet<_> = stale.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains("component::cloudnative-pg"));
        assert!(names.contains("template::dify"));
        assert!(!names.contains("component::tailscale-operator"));
        assert!(!names.contains("component::traefik"));
        let exact = select(
            &candidates,
            &["component::cloudnative-pg".to_owned()].into(),
            |_| true,
        );
        assert_eq!(
            exact.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["component::cloudnative-pg"]
        );
    }

    #[test]
    fn freshness_requires_the_digest_dependency_and_release_pins() {
        let pins = Pins::read(&root()).unwrap();
        let mut want = pins.environment(profile("rke2", 1), "arm64");
        want.source_digest = Some("h1:source".to_owned());
        want.dependencies = [("traefik".to_owned(), "h1:dep".to_owned())].into();
        let mut observed = want.clone();
        observed.kubernetes_version = Some("v1.37.3".to_owned());
        assert!(same_inputs(&observed, &want));

        for other in [
            pins.environment(profile("kubesolo", 1), "arm64"),
            pins.environment(profile("rke2", 1), "amd64"),
            Environment {
                source_digest: Some("h1:old".to_owned()),
                ..observed.clone()
            },
            Environment {
                dependencies: BTreeMap::new(),
                ..observed.clone()
            },
            Environment {
                distribution_version: Some("v1.37.2+rke2r1".to_owned()),
                ..observed.clone()
            },
            Environment {
                add_ons: BTreeMap::new(),
                ..observed
            },
        ] {
            assert!(!same_inputs(&other, &want), "{other:?}");
        }
        let kind = profile("kind", 1);
        let want = pins.environment(kind, "amd64");
        let observed = Environment {
            kubernetes_version: Some("v1.36.0".to_owned()),
            ..want.clone()
        };
        assert!(!same_inputs(&observed, &want));
    }

    #[test]
    fn merging_one_observation_replaces_only_its_identity_and_drops_old_inputs() {
        let root = root();
        let catalog = Catalog::read(&root).unwrap();
        let pins = Pins::read(&root).unwrap();
        let subjects = subjects(&root, &catalog).unwrap();
        let traefik = subjects
            .iter()
            .find(|subject| subject.name == "component::traefik")
            .unwrap();
        let ghost = subjects
            .iter()
            .find(|subject| subject.name == "template::ghost")
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let into = dir.path().join("measurements");
        let upload = dir.path().join("downloaded");
        let observed = |subject: &Subject<'_>, profile, arch| Environment {
            result: RunResult::Passed,
            measured_on: "2026-12-07".to_owned(),
            ..subject.inputs(&pins, profile, arch)
        };
        let first = observed(traefik, profile("kind", 1), "amd64");
        let other = observed(traefik, profile("kind", 3), "arm64");
        let outdated = Environment {
            source_digest: Some("h1:old".to_owned()),
            ..observed(traefik, profile("kind", 3), "amd64")
        };
        let failure = Environment {
            result: RunResult::Failed,
            ..first.clone()
        };
        let component = |runs| MeasurementFile {
            component: Some("traefik".to_owned()),
            template: None,
            environments: runs,
        };

        let target = traefik.path(&into);
        measurements::write(
            &target,
            &component(vec![first.clone(), other.clone(), outdated]),
        )
        .unwrap();
        let job = upload.join("kind-amd64/one.json");
        measurements::write(&job, &component(vec![failure.clone()])).unwrap();
        let template = upload.join("ghost.json");
        let template_run = observed(ghost, profile("kind", 1), "amd64");
        measurements::write(
            &template,
            &MeasurementFile {
                component: None,
                template: Some("ghost".to_owned()),
                environments: vec![template_run.clone()],
            },
        )
        .unwrap();
        let removed = into.join("templates/removed.json");
        measurements::write(
            &removed,
            &MeasurementFile {
                component: None,
                template: Some("removed".to_owned()),
                environments: vec![],
            },
        )
        .unwrap();

        merge(&root, &into, &[upload]).unwrap();
        assert_eq!(
            measurements::read(&target).unwrap().unwrap(),
            component(vec![failure, other.clone()])
        );
        assert_eq!(
            measurements::read(&ghost.path(&into))
                .unwrap()
                .unwrap()
                .environments,
            [template_run]
        );
        assert!(!removed.exists());

        measurements::write(&job, &component(vec![first.clone()])).unwrap();
        merge(&root, &into, std::slice::from_ref(&job)).unwrap();
        assert_eq!(
            measurements::read(&target).unwrap().unwrap(),
            component(vec![first, other])
        );

        fs::write(&job, b"{").unwrap();
        assert!(merge(&root, &into, &[job]).is_err());
    }
}
