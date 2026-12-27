//! Idle working set and CPU from the kubelet summary API.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use http::Request;
use k8s_openapi::api::apps::v1::ReplicaSet;
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::{Node, Pod};
use kube::api::ListParams;
use kube::{Api, Client, ResourceExt};
use serde::Deserialize;
use tokio::time::{Instant, sleep_until};
use zeabur_catalog_engine::quantity;
use zeabur_catalog_format::api::PodUsage;

use crate::Result;
use crate::load::{Load, Network, Networks};

pub(crate) type PodKey = (String, String);
type Workload = (String, String);
pub(crate) type Samples = BTreeMap<PodKey, Sample>;

const WINDOW: usize = 5;
pub(crate) const INTERVAL: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Default)]
pub(crate) struct Sample {
    memory: f64,
    cpu: f64,
}

#[derive(Deserialize)]
struct Summary {
    #[serde(default)]
    pods: Vec<PodStats>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PodStats {
    pod_ref: PodRef,
    memory: Option<Memory>,
    cpu: Option<Cpu>,
    network: Option<Network>,
}

#[derive(Deserialize)]
struct PodRef {
    namespace: String,
    name: String,
    uid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Memory {
    working_set_bytes: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cpu {
    usage_nano_cores: Option<f64>,
}

/// Uses names because the kubelet and API server give static Pods different UIDs.
pub(crate) async fn names(client: &Client) -> Result<BTreeSet<PodKey>> {
    Ok(Api::<Pod>::all(client.clone())
        .list(&ListParams::default())
        .await?
        .items
        .iter()
        .filter_map(|pod| Some((pod.namespace()?, pod.name_any())))
        .collect())
}

pub(crate) struct Scope<'a> {
    namespaces: BTreeSet<&'a str>,
    before: BTreeSet<PodKey>,
    nodes: Vec<String>,
}

impl<'a> Scope<'a> {
    pub(crate) async fn new(
        client: &Client,
        namespaces: BTreeSet<&'a str>,
        before: BTreeSet<PodKey>,
    ) -> Result<Self> {
        let nodes = Api::<Node>::all(client.clone())
            .list(&ListParams::default())
            .await?
            .items
            .iter()
            .map(ResourceExt::name_any)
            .collect();
        Ok(Self {
            namespaces,
            before,
            nodes,
        })
    }

    pub(crate) fn includes(&self, key: &PodKey) -> bool {
        self.namespaces.contains(key.0.as_str()) && !self.before.contains(key)
    }

    pub(crate) fn nodes(&self) -> &[String] {
        &self.nodes
    }

    pub(crate) async fn samples(&self, client: &Client) -> Result<(Samples, Networks)> {
        let mut samples = Samples::new();
        let mut networks = Networks::new();
        for node in &self.nodes {
            let request = Request::get(format!("/api/v1/nodes/{node}/proxy/stats/summary"))
                .body(Vec::new())?;
            let summary: Summary = client.request(request).await?;
            samples.extend(summary.pods.into_iter().filter_map(|pod| {
                let key = (pod.pod_ref.namespace, pod.pod_ref.name);
                self.includes(&key).then(|| {
                    if let Some(network) = pod.network {
                        networks.insert((key.clone(), pod.pod_ref.uid), network);
                    }
                    (
                        key,
                        Sample {
                            memory: pod
                                .memory
                                .and_then(|m| m.working_set_bytes)
                                .unwrap_or_default()
                                / 1_048_576.0,
                            cpu: pod.cpu.and_then(|c| c.usage_nano_cores).unwrap_or_default()
                                / 1_000_000.0,
                        },
                    )
                })
            }));
        }
        Ok((samples, networks))
    }
}

/// Takes the median over the last five samples, then over each workload's pods.
pub(crate) async fn measure(
    client: &Client,
    scope: &Scope<'_>,
    mut load: Option<&mut Load>,
) -> Result<Vec<PodUsage>> {
    let end = Instant::now() + Duration::from_secs(180);
    let mut window = Vec::with_capacity(WINDOW);
    loop {
        let next = Instant::now() + INTERVAL;
        let samples = match &mut load {
            Some(load) => load.sample(client, scope).await?,
            None => scope.samples(client).await?.0,
        };
        window.push(samples);
        if window.len() == WINDOW {
            if stable(&window) || Instant::now() >= end {
                break;
            }
            drop(window.remove(0));
        }
        sleep_until(next).await;
    }
    let workloads = workloads(client, &scope.namespaces).await?;
    Ok(fold(&window, &workloads))
}

fn stable(window: &[Samples]) -> bool {
    let totals: Vec<_> = window
        .iter()
        .map(|sample| {
            sample
                .values()
                .fold(Sample::default(), |totals, pod| Sample {
                    memory: totals.memory + pod.memory,
                    cpu: totals.cpu + pod.cpu,
                })
        })
        .collect();
    let (memory, memory_spread) = median_spread(totals.iter().map(|s| s.memory));
    let (cpu, cpu_spread) = median_spread(totals.iter().map(|s| s.cpu));
    memory_spread <= 0.05 * memory && cpu_spread <= f64::max(10.0, 0.25 * cpu)
}

/// Resolves the controller of each Pod past a `ReplicaSet` or Job.
async fn workloads(
    client: &Client,
    namespaces: &BTreeSet<&str>,
) -> Result<BTreeMap<PodKey, Workload>> {
    let params = ListParams::default();
    let mut result = BTreeMap::new();
    for ns in namespaces {
        let (pods, sets, jobs) = tokio::try_join!(
            async {
                Api::<Pod>::namespaced(client.clone(), ns)
                    .list(&params)
                    .await
            },
            async {
                Api::<ReplicaSet>::namespaced(client.clone(), ns)
                    .list(&params)
                    .await
            },
            async {
                Api::<Job>::namespaced(client.clone(), ns)
                    .list(&params)
                    .await
            },
        )?;
        let parents: BTreeMap<_, _> = sets
            .items
            .iter()
            .filter_map(|object| {
                owner(object).map(|owner| (("ReplicaSet".to_owned(), object.name_any()), owner))
            })
            .chain(jobs.items.iter().filter_map(|object| {
                owner(object).map(|owner| (("Job".to_owned(), object.name_any()), owner))
            }))
            .collect();
        result.extend(pods.items.iter().map(|pod| {
            let name = pod.name_any();
            let mut workload = owner(pod).unwrap_or_else(|| ("Pod".to_owned(), name.clone()));
            let mut seen = BTreeSet::new();
            while seen.insert(workload.clone()) {
                let Some(parent) = parents.get(&workload) else {
                    break;
                };
                workload.clone_from(parent);
            }
            (((*ns).to_owned(), name), workload)
        }));
    }
    Ok(result)
}

fn owner(resource: &impl ResourceExt) -> Option<Workload> {
    resource
        .owner_references()
        .iter()
        .find(|owner| owner.controller == Some(true))
        .map(|owner| (owner.kind.clone(), owner.name.clone()))
}

/// Only pods present in the final sample contribute to a workload.
fn fold(window: &[Samples], workloads: &BTreeMap<PodKey, Workload>) -> Vec<PodUsage> {
    let mut grouped: BTreeMap<_, Vec<Sample>> = BTreeMap::new();
    for key in window.last().into_iter().flat_map(Samples::keys) {
        let samples: Vec<_> = window.iter().filter_map(|sample| sample.get(key)).collect();
        let workload = workloads
            .get(key)
            .cloned()
            .unwrap_or_else(|| ("Pod".to_owned(), key.1.clone()));
        grouped.entry(workload).or_default().push(Sample {
            memory: median_spread(samples.iter().map(|s| s.memory)).0,
            cpu: median_spread(samples.iter().map(|s| s.cpu)).0,
        });
    }
    grouped
        .into_iter()
        .map(|((kind, workload), pods)| {
            let memory = median_spread(pods.iter().map(|s| s.memory)).0;
            let cpu = median_spread(pods.iter().map(|s| s.cpu)).0;
            PodUsage {
                kind,
                workload,
                memory: usage_quantity(memory, "Mi"),
                cpu: usage_quantity(cpu, "m"),
            }
        })
        .collect()
}

/// Rounds a measurement to its reporting unit before encoding it.
fn usage_quantity(value: f64, unit: &str) -> String {
    let value = value.round();
    if value.abs() < 1.0 {
        return "0".to_owned();
    }
    let text = format!("{value:.0}{unit}");
    quantity::canonical(&text).unwrap_or(text)
}

/// Uses the upper middle sample when the number of samples is even.
fn median_spread(samples: impl Iterator<Item = f64>) -> (f64, f64) {
    let mut sorted: Vec<_> = samples.collect();
    sorted.sort_by(f64::total_cmp);
    let median = sorted.get(sorted.len() / 2).copied().unwrap_or_default();
    let spread = sorted
        .first()
        .zip(sorted.last())
        .map_or(0.0, |(low, high)| high - low);
    (median, spread)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_pods_in_release_namespaces_contribute() {
        let key = |ns: &str, name: &str| (ns.to_owned(), name.to_owned());
        let scope = Scope {
            namespaces: ["system"].into(),
            before: [key("system", "existing")].into(),
            nodes: Vec::new(),
        };
        assert!(scope.includes(&key("system", "operator")));
        assert!(!scope.includes(&key("system", "existing")));
        assert!(!scope.includes(&key("catalog-smoke", "operator")));
    }

    #[test]
    fn quantities_round_to_whole_mib_and_millicores() {
        assert_eq!(usage_quantity(31.4, "Mi"), "31Mi");
        assert_eq!(usage_quantity(3.5, "m"), "4m");
        assert_eq!(usage_quantity(0.4, "m"), "0");
        assert_eq!(usage_quantity(1000.0, "m"), "1");
    }

    #[test]
    fn workload_uses_live_pods_and_the_upper_median() {
        let key = |name: &str| ("system".to_owned(), name.to_owned());
        let sample = |memory, cpu| Sample { memory, cpu };
        let window = [
            [
                (key("old"), sample(500.0, 20.0)),
                (key("a"), sample(9.0, 1.0)),
            ]
            .into(),
            [(key("a"), sample(11.0, 2.0)), (key("b"), sample(15.0, 3.0))].into(),
        ];
        let deployment = ("Deployment".to_owned(), "web".to_owned());
        let pods = fold(
            &window,
            &[(key("a"), deployment.clone()), (key("b"), deployment)].into(),
        );
        assert_eq!(
            pods,
            [PodUsage {
                workload: "web".to_owned(),
                kind: "Deployment".to_owned(),
                memory: "15Mi".to_owned(),
                cpu: "3m".to_owned()
            }]
        );
    }

    #[test]
    fn stability_limits_memory_and_cpu_independently() {
        let samples = |memory, cpu| {
            [
                BTreeMap::from([(
                    ("ns".to_owned(), "pod".to_owned()),
                    Sample {
                        memory: 100.0,
                        cpu: 20.0,
                    },
                )]),
                BTreeMap::from([(("ns".to_owned(), "pod".to_owned()), Sample { memory, cpu })]),
            ]
        };
        assert!(stable(&samples(104.0, 30.0)));
        assert!(!stable(&samples(106.0, 30.0)));
        assert!(!stable(&samples(104.0, 31.0)));
    }
}
