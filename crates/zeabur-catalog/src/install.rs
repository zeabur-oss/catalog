//! Install and remove from a catalog release over a kubeconfig.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Args;
use k8s_openapi::jiff::SignedDuration;
use serde::de::DeserializeOwned;
use tempfile::TempDir;
use tokio::runtime::Runtime;
use tokio::time::Instant;
use zeabur_catalog_engine::apply::Applied;
use zeabur_catalog_engine::inputs::Values;
use zeabur_catalog_engine::plan::{Action, StepPlan};
use zeabur_catalog_engine::snapshot::Snapshot;
use zeabur_catalog_engine::template;
use zeabur_catalog_format::input::Scalar;
use zeabur_catalog_kube::{KubeCluster, Run, TakeOver, apply_template, install, remove};

use crate::{CacheArgs, api, output, render};

const DEFAULT_TIMEOUT: &str = "20m";

/// The cluster and catalog release.
#[derive(Args)]
pub(crate) struct ClusterArgs {
    /// The kubeconfig file. Uses its current context.
    #[arg(long)]
    kubeconfig: PathBuf,
    /// Read the static API from this directory. Defaults to the API of the checkout.
    #[arg(long)]
    api: Option<PathBuf>,
    #[command(flatten)]
    cache: CacheArgs,
    /// The components or templates, in order.
    #[arg(required = true)]
    ids: Vec<String>,
}

#[derive(Args)]
pub(crate) struct InstallArgs {
    #[command(flatten)]
    cluster: ClusterArgs,
    /// A JSON file with component values by ID, or template inputs by name with --template.
    #[arg(long)]
    values: Option<PathBuf>,
    /// The time limit for each ID.
    #[arg(long, default_value = DEFAULT_TIMEOUT, value_parser = duration)]
    timeout: Duration,
    /// Apply templates into new namespaces.
    #[arg(long)]
    template: bool,
    /// The namespace of a single template. Defaults to the template ID.
    #[arg(long, requires = "template")]
    namespace: Option<String>,
    /// Take over the fields of an object that another field manager owns, as `Kind/name` or
    /// `Kind/namespace/name`. Nothing else is forced. Repeat it for each object.
    #[arg(long, value_name = "OBJECT", value_parser = take_over)]
    take_over: Vec<TakeOver>,
}

fn take_over(object: &str) -> Result<TakeOver, String> {
    let parts: Vec<&str> = object.split('/').collect();
    let (kind, namespace, name) = match parts[..] {
        [kind, name] => (kind, None, name),
        [kind, namespace, name] => (kind, Some(namespace), name),
        _ => return Err("expected Kind/name or Kind/namespace/name".to_owned()),
    };
    if [kind, name].contains(&"") || namespace == Some("") {
        return Err("expected Kind/name or Kind/namespace/name".to_owned());
    }
    Ok(TakeOver {
        kind: kind.to_owned(),
        name: name.to_owned(),
        namespace: namespace.map(str::to_owned),
    })
}

pub(crate) fn install_command(root: &Path, args: InstallArgs) -> Result<(), String> {
    let InstallArgs {
        cluster,
        timeout,
        template,
        namespace,
        values: file,
        take_over,
    } = args;
    if namespace.is_some() && cluster.ids.len() != 1 {
        return Err("--namespace requires a single template ID".to_owned());
    }
    let values: Values = if template {
        Values::new()
    } else {
        read_values(file.as_deref())?
    };
    let inputs: BTreeMap<String, Scalar> = if template {
        read_values(file.as_deref())?
    } else {
        BTreeMap::new()
    };
    with_cluster(root, cluster, |cluster, snapshot, cache, ids| async move {
        if template {
            for id in ids {
                let file = snapshot.templates.get(&id).ok_or_else(|| {
                    snapshot
                        .template_problems
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| format!("unknown template {id}"))
                })?;
                let options = template::Options {
                    namespace: namespace.as_deref().unwrap_or(&id),
                    inputs: &inputs,
                };
                apply_template(
                    &cluster,
                    &id,
                    &file.template,
                    &file.manifests,
                    options,
                    &[],
                    deadline(timeout)?,
                )
                .await
                .map_err(|e| format!("{id}: {e}"))?;
                output::print(&format!("applied template {id} in {}", options.namespace));
            }
            Ok(())
        } else {
            components(
                &cluster,
                &snapshot,
                &cache,
                &ids,
                Inputs {
                    values: &values,
                    take_over: &take_over,
                },
                timeout,
                Action::Install,
            )
            .await
        }
    })
}

pub(crate) fn remove_command(root: &Path, args: ClusterArgs) -> Result<(), String> {
    let timeout = duration(DEFAULT_TIMEOUT)?;
    with_cluster(root, args, |cluster, snapshot, cache, ids| async move {
        components(
            &cluster,
            &snapshot,
            &cache,
            &ids,
            Inputs {
                values: &Values::new(),
                take_over: &[],
            },
            timeout,
            Action::Remove,
        )
        .await
    })
}

fn with_cluster<F>(
    root: &Path,
    args: ClusterArgs,
    run: impl FnOnce(KubeCluster, Snapshot, render::Cache, Vec<String>) -> F,
) -> Result<(), String>
where
    F: Future<Output = Result<(), String>>,
{
    let cache = args.cache.open(false)?;
    // The checkout's API lives in `_api` until the run ends: the snapshot names its CRD files.
    let (snapshot, _api) = snapshot(root, args.api.as_deref(), &cache)?;
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(async move {
        let cluster = KubeCluster::from_kubeconfig(args.kubeconfig)
            .await
            .map_err(|e| e.to_string())?;
        run(cluster, snapshot, cache, args.ids).await
    })
}

/// What a person gives an install.
struct Inputs<'a> {
    values: &'a Values,
    take_over: &'a [TakeOver],
}

async fn components(
    cluster: &KubeCluster,
    snapshot: &Snapshot,
    cache: &render::Cache,
    ids: &[String],
    inputs: Inputs<'_>,
    timeout: Duration,
    action: Action,
) -> Result<(), String> {
    for id in ids {
        if let Some(problem) = snapshot.problems.get(id) {
            return Err(format!("{id}: {problem}"));
        }
        let run = Run {
            snapshot,
            given: inputs.values,
            manifests: &|download| cache.download(&download.url),
            deadline: deadline(timeout)?,
            health: true,
            acme_registration: true,
            on_step: Some(step_written),
            take_over: inputs.take_over,
        };
        let result = match action {
            Action::Install => install(cluster, &run, id).await,
            Action::Remove => remove(cluster, &run, id).await,
        };
        let plan = result.map_err(|e| format!("{id}: {e}"))?;
        match action {
            Action::Install => output::print(&format!("installed {id}")),
            Action::Remove => {
                let leftovers = if plan.leftovers.is_empty() {
                    "none".to_owned()
                } else {
                    plan.leftovers.join(", ")
                };
                output::print(&format!("removed {id} (leftovers: {leftovers})"));
            }
        }
    }
    Ok(())
}

fn step_written(step: &StepPlan, applied: &Applied) {
    output::print(&format!("wrote step {}/{}", step.component, step.release));
    for object in &applied.written {
        for warning in &object.written.warnings {
            output::info(warning);
        }
    }
}

fn duration(value: &str) -> Result<Duration, String> {
    let signed: SignedDuration = value
        .parse()
        .map_err(|e| format!("invalid timeout {value}: {e}"))?;
    Duration::try_from(signed).map_err(|e| format!("invalid timeout {value}: {e}"))
}

fn deadline(timeout: Duration) -> Result<Instant, String> {
    Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| "timeout is too large".to_owned())
}

fn read_values<T: DeserializeOwned + Default>(file: Option<&Path>) -> Result<T, String> {
    file.map_or_else(
        || Ok(T::default()),
        |path| {
            let result = (|| {
                Ok::<_, Box<dyn std::error::Error>>(serde_json::from_slice(&fs::read(path)?)?)
            })();
            result.map_err(|e| format!("{}: {e}", path.display()))
        },
    )
}

/// The snapshot of the API at `from`, or of one built from the checkout at `root`. The built API
/// is in the returned directory, which must outlive every read of the snapshot's files.
fn snapshot(
    root: &Path,
    from: Option<&Path>,
    cache: &render::Cache,
) -> Result<(Snapshot, Option<TempDir>), String> {
    let version_dir = format!("v{}", api::MAJOR);
    if let Some(from) = from {
        let snapshot = zeabur_catalog_kube::load_snapshot(&from.join(version_dir))?;
        return Ok((snapshot, None));
    }
    built(|dir| api::write(root, "0.0.0", &api::commit(root)?, dir, cache))
}

/// The snapshot of the API that `write` puts in a new temporary directory, with the directory.
fn built(
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(Snapshot, Option<TempDir>), String> {
    let temp = tempfile::tempdir()
        .map_err(|e| format!("cannot create a directory for the checkout API: {e}"))?;
    let dir = temp.path().join(format!("v{}", api::MAJOR));
    // A checkout is no release; a release's version and measurements are in its files.
    write(&dir)?;
    let snapshot = zeabur_catalog_kube::load_snapshot(&dir)?;
    Ok((snapshot, Some(temp)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Given an API built in a temporary directory, when its snapshot is made, then the directory
    /// is returned with it, so a `file://` CRD file the snapshot names can still be read.
    #[test]
    fn the_built_api_stays_while_its_snapshot_is_used() {
        let (snapshot, dir) = built(|dir| {
            fs::create_dir_all(dir.join("crds")).map_err(|e| e.to_string())?;
            fs::write(dir.join("crds/a.yaml"), "kind: CustomResourceDefinition\n")
                .map_err(|e| e.to_string())?;
            let index = serde_json::json!({
                "catalog": {"version": "0.0.0", "commit": "0".repeat(40)},
                "kubernetes": [], "distributions": [], "components": [], "templates": []
            });
            fs::write(dir.join("catalog.json"), index.to_string()).map_err(|e| e.to_string())
        })
        .unwrap();
        assert!(snapshot.components.is_empty());
        let dir = dir.expect("the API directory is kept");
        let url = format!("file://{}/v3/crds/a.yaml", dir.path().display());
        let bytes = zeabur_catalog_kube::manifest(dir.path(), true, &url).unwrap();
        assert_eq!(bytes, b"kind: CustomResourceDefinition\n");
    }

    /// Given a take-over named by kind, name and an optional namespace, when it is parsed, then
    /// the parts are kept; anything else is refused.
    #[test]
    fn a_take_over_names_one_object() {
        let crd = take_over("CustomResourceDefinition/ingressroutes.traefik.io").unwrap();
        assert_eq!(crd.namespace, None);
        assert_eq!(crd.name, "ingressroutes.traefik.io");
        let map = take_over("ConfigMap/demo/settings").unwrap();
        assert_eq!(map.namespace.as_deref(), Some("demo"));
        for bad in [
            "",
            "ConfigMap",
            "ConfigMap/",
            "/name",
            "a/b/c/d",
            "ConfigMap//name",
        ] {
            assert!(take_over(bad).is_err(), "{bad}");
        }
    }
}
