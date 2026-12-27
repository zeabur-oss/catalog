//! Check the idle memory budget on one-node kind, amd64.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::Deserialize;
use zeabur_catalog_e2e::measurements;
use zeabur_catalog_engine::inputs::Settings;
use zeabur_catalog_engine::quantity::Quantity;
use zeabur_catalog_format::Catalog;
use zeabur_catalog_format::api::{Environment, MeasuredDistribution, PodUsage, RunResult};
use zeabur_catalog_format::contributions::Contributions;

use crate::render::Cache;

/// `config/budget.yaml`.
#[derive(Deserialize)]
struct Budget {
    #[serde(rename = "budgetMiB")]
    budget_mib: f64,
    components: Vec<String>,
}

/// Reports the total and fails on a missing measurement or a budget overrun.
pub(crate) fn check(root: &Path, measurements: &Path, cache: &Cache) -> Result<(), String> {
    let config = fs::read_to_string(root.join("config/budget.yaml")).map_err(|e| e.to_string())?;
    let budget: Budget = serde_saphyr::from_str(&config).map_err(|e| e.to_string())?;
    let catalog = Catalog::read(root).map_err(|e| e.to_string())?;
    let versions = crate::render::kube_versions(root)?;
    let version = versions
        .last()
        .ok_or("config/kubernetes.yaml has no versions")?;
    let contributions = Contributions::of(
        &catalog.components,
        catalog.components.keys().map(String::as_str),
    );
    let settings = Settings::default();
    let mut total = 0_i128;
    for id in &budget.components {
        let component = catalog
            .components
            .get(id)
            .ok_or_else(|| format!("config/budget.yaml: unknown component {id}"))?;
        let file = measurements::read(&measurements.join("components").join(format!("{id}.json")))
            .map_err(|e| e.to_string())?;
        let pods = file
            .as_ref()
            .and_then(|file| latest(&file.environments))
            .ok_or_else(|| format!("{id}: not measured on 1-node kind amd64"))?;
        let mut replicas = BTreeMap::new();
        for release in &component.releases {
            let objects = cache.render(&settings, release, version, &contributions, id)?;
            for doc in crate::render::documents(&objects)? {
                let head = Head::deserialize(&doc).map_err(|e| e.to_string())?;
                if matches!(
                    head.kind.as_str(),
                    "Deployment" | "StatefulSet" | "DaemonSet"
                ) {
                    let spec = Workload::deserialize(&doc).map_err(|e| e.to_string())?.spec;
                    replicas.insert(
                        (head.kind, head.metadata.name.unwrap_or_default()),
                        spec.replicas.unwrap_or(1),
                    );
                }
            }
        }
        let memory = bytes(pods, &replicas).map_err(|error| format!("{id}: {error}"))?;
        total = total
            .checked_add(memory)
            .ok_or("budget total out of range")?;
        crate::output::print(&format!("{id:<48} {memory:>12} bytes"));
    }
    let limit = parse(&format!("{:.0}Mi", budget.budget_mib))?;
    crate::output::print(&format!("{:<48} {total:>12} bytes of {limit}", "total"));
    if total > limit {
        return Err(format!("{total} bytes exceeds the {limit} byte budget"));
    }
    Ok(())
}

#[derive(Deserialize)]
struct Head {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    metadata: ObjectMeta,
}

#[derive(Deserialize)]
struct Workload {
    spec: Scale,
}

#[derive(Deserialize)]
struct Scale {
    replicas: Option<i32>,
}

fn parse(memory: &str) -> Result<i128, String> {
    Quantity::parse(memory)
        .and_then(|quantity| quantity.scaled_value(0))
        .ok_or_else(|| format!("invalid memory quantity {memory}"))
}

fn bytes(pods: &[PodUsage], replicas: &BTreeMap<(String, String), i32>) -> Result<i128, String> {
    for ((kind, name), count) in replicas {
        if *count > 0
            && !pods
                .iter()
                .any(|pod| pod.kind == *kind && pod.workload == *name)
        {
            return Err(format!("missing measurement for {kind}/{name}"));
        }
    }
    pods.iter().try_fold(0_i128, |total, pod| {
        let replicas = replicas
            .get(&(pod.kind.clone(), pod.workload.clone()))
            .copied()
            .unwrap_or(1);
        parse(&pod.memory)?
            .checked_mul(i128::from(replicas.max(0)))
            .and_then(|memory| total.checked_add(memory))
            .ok_or_else(|| "budget total out of range".to_owned())
    })
}

/// Uses the newest passing Kubernetes version, regardless of measurement date.
fn latest(runs: &[Environment]) -> Option<&[PodUsage]> {
    runs.iter()
        .filter(|run| {
            matches!(run.distribution, MeasuredDistribution::Kind(_))
                && run.nodes == 1
                && run.platform.os == "linux"
                && run.platform.architecture == "amd64"
                && run.result == RunResult::Passed
        })
        .max_by(|a, b| {
            let a = a.kubernetes_version.as_deref().unwrap_or_default();
            let b = b.kubernetes_version.as_deref().unwrap_or_default();
            match (version(a), version(b)) {
                (Some(a), Some(b)) => a.cmp(&b),
                _ => a.cmp(b),
            }
        })
        .filter(|run| !run.pods.is_empty())
        .map(|run| run.pods.as_slice())
}

fn version(text: &str) -> Option<Vec<u64>> {
    text.trim_start_matches('v')
        .split(['-', '+'])
        .next()?
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_uses_the_latest_passing_one_node_kind_amd64_run() {
        let pins =
            measurements::Pins::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
        let run = |profile, arch, version: &str, memory: &str| Environment {
            kubernetes_version: Some(version.to_owned()),
            result: RunResult::Passed,
            pods: vec![PodUsage {
                workload: "web".to_owned(),
                kind: "Deployment".to_owned(),
                memory: memory.to_owned(),
                cpu: "0".to_owned(),
            }],
            ..pins.environment(profile, arch)
        };
        let [kind, large_kind, k3s, ..] = measurements::Profile::ALL;
        let wanted = run(kind, "amd64", "v1.36.4", "30Mi");
        let runs = [
            run(kind, "amd64", "v1.9.0", "10Mi"),
            run(kind, "arm64", "v1.37.0", "90Mi"),
            run(large_kind, "amd64", "v1.37.0", "90Mi"),
            run(k3s, "amd64", "v1.37.0", "90Mi"),
            Environment {
                result: RunResult::Failed,
                ..run(kind, "amd64", "v1.37.0", "90Mi")
            },
            wanted.clone(),
        ];
        assert_eq!(latest(&runs), Some(wanted.pods.as_slice()));
        let mut empty = run(kind, "amd64", "v1.37.0", "0");
        empty.pods.clear();
        assert_eq!(latest(&[wanted, empty]), None);
    }

    #[test]
    fn a_measured_zero_cannot_cover_another_workload() {
        let pods = [PodUsage {
            kind: "Deployment".into(),
            workload: "web".into(),
            memory: "0".into(),
            cpu: "0".into(),
        }];
        let mut replicas = BTreeMap::from([(("Deployment".into(), "web".into()), 1)]);
        replicas.insert(("Deployment".into(), "disabled".into()), 0);
        assert_eq!(bytes(&pods, &replicas), Ok(0));
        replicas.insert(("StatefulSet".into(), "web".into()), 1);
        assert_eq!(
            bytes(&pods, &replicas),
            Err("missing measurement for StatefulSet/web".into())
        );
    }

    #[test]
    fn totals_scale_by_rendered_replicas_and_default_to_one() {
        let pod = |kind: &str, workload: &str, memory: &str| PodUsage {
            workload: workload.to_owned(),
            kind: kind.to_owned(),
            memory: memory.to_owned(),
            cpu: "3m".to_owned(),
        };
        let pods = [
            pod("Deployment", "web", "11Mi"),
            pod("StatefulSet", "operator-created", "5Mi"),
        ];
        assert_eq!(
            bytes(
                &pods,
                &BTreeMap::from([(("Deployment".into(), "web".into()), 2)])
            )
            .unwrap(),
            27 * 1024 * 1024
        );
    }
}
