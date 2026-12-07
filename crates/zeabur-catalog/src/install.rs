//! Install and remove from a catalog release over a kubeconfig.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Args;
use k8s_openapi::jiff::{SignedDuration, Timestamp};
use serde::de::DeserializeOwned;
use tokio::runtime::Runtime;
use tokio::time::Instant;
use zeabur_catalog_engine::apply::Applied;
use zeabur_catalog_engine::inputs::Values;
use zeabur_catalog_engine::plan::{Action, StepPlan};
use zeabur_catalog_engine::snapshot::{self, Fetched, Snapshot};
use zeabur_catalog_engine::template;
use zeabur_catalog_kube::{KubeCluster, Run, apply_template, install, remove};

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
    /// The domain for a template that routes one.
    #[arg(long, requires = "template")]
    domain: Option<String>,
    /// The cert-manager `ClusterIssuer` for a template that requests certificates.
    #[arg(long, requires = "template")]
    cluster_issuer: Option<String>,
}

pub(crate) fn install_command(root: &Path, args: InstallArgs) -> Result<(), String> {
    let InstallArgs {
        cluster,
        timeout,
        template,
        namespace,
        domain,
        cluster_issuer,
        values: file,
    } = args;
    if namespace.is_some() && cluster.ids.len() != 1 {
        return Err("--namespace requires a single template ID".to_owned());
    }
    let values: Values = if template {
        Values::new()
    } else {
        read_values(file.as_deref())?
    };
    let inputs: BTreeMap<String, String> = if template {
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
                    domain: domain.as_deref(),
                    cluster_issuer: cluster_issuer.as_deref(),
                    inputs: &inputs,
                };
                apply_template(
                    &cluster,
                    &id,
                    &file.template,
                    &file.manifests,
                    options,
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
                &values,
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
            &Values::new(),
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
    let snapshot = snapshot(root, args.api.as_deref(), &cache)?;
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(async move {
        let cluster = KubeCluster::from_kubeconfig(args.kubeconfig)
            .await
            .map_err(|e| e.to_string())?;
        run(cluster, snapshot, cache, args.ids).await
    })
}

async fn components(
    cluster: &KubeCluster,
    snapshot: &Snapshot,
    cache: &render::Cache,
    ids: &[String],
    values: &Values,
    timeout: Duration,
    action: Action,
) -> Result<(), String> {
    for id in ids {
        if let Some(problem) = snapshot.problems.get(id) {
            return Err(format!("{id}: {problem}"));
        }
        let run = Run {
            snapshot,
            given: values,
            manifests: &|download| cache.download(&download.url),
            deadline: deadline(timeout)?,
            health: true,
            on_step: Some(step_written),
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
        |path| serde_json::from_slice(&read(path)?).map_err(|e| format!("{}: {e}", path.display())),
    )
}

fn snapshot(root: &Path, from: Option<&Path>, cache: &render::Cache) -> Result<Snapshot, String> {
    let version_dir = format!("v{}", api::MAJOR);
    if let Some(from) = from {
        return load(&from.join(version_dir));
    }
    let temp = tempfile::tempdir()
        .map_err(|e| format!("cannot create a directory for the checkout API: {e}"))?;
    let path = root.join("VERSION");
    let version = match fs::read_to_string(&path) {
        Ok(version) => version,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "0.0.0".to_owned(),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let dir = temp.path().join(version_dir);
    api::write(root, version.trim(), &api::commit(root)?, &dir, cache)?;
    load(&dir)
}

fn load(dir: &Path) -> Result<Snapshot, String> {
    let index = snapshot::index(&read(&dir.join("catalog.json"))?).map_err(|e| e.to_string())?;
    let fetched = Fetched {
        components: index
            .components
            .iter()
            .map(|entry| {
                let id = &entry.id;
                let file = dir.join(format!("components/{id}.json"));
                let decoded = read(&file).and_then(|bytes| {
                    snapshot::component(&index, id, &bytes).map_err(|e| e.to_string())?
                });
                (id.clone(), decoded)
            })
            .collect(),
        templates: index
            .templates
            .iter()
            .map(|entry| {
                let id = &entry.id;
                let file = dir.join(format!("templates/{id}.json"));
                let decoded = read(&file).and_then(|bytes| {
                    snapshot::template(&index, id, &bytes).map_err(|e| e.to_string())?
                });
                (id.clone(), decoded)
            })
            .collect(),
    };
    Snapshot::assemble(index, fetched, None, Timestamp::now()).map_err(|e| e.to_string())
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}
