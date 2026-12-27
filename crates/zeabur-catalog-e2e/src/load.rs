//! Measures hourly idle load and totals for one component check.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use http::Request;
use k8s_openapi::api::core::v1::Pod;
use kube::api::ListParams;
use kube::{Api, Client, ResourceExt};
use serde::Deserialize;
use tokio::time::{Instant, sleep};

use crate::Result;
use crate::idle::{INTERVAL, PodKey, Samples, Scope};

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Counters<T> {
    network_bytes: T,
    disk_write_bytes: T,
    api_writes: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Limits {
    at_rest: Counters<f64>,
    at_work: Counters<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Exception {
    reason: String,
    #[serde(default)]
    at_rest: Counters<Option<f64>>,
    #[serde(default)]
    at_work: Counters<Option<f64>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    defaults: Limits,
    exceptions: BTreeMap<String, Exception>,
}

impl Counters<f64> {
    fn valid(self) -> bool {
        [self.network_bytes, self.disk_write_bytes, self.api_writes]
            .into_iter()
            .all(|value| value.is_finite() && value >= 0.0)
    }

    fn apply(&mut self, changes: Counters<Option<f64>>) {
        self.network_bytes = changes.network_bytes.unwrap_or(self.network_bytes);
        self.disk_write_bytes = changes.disk_write_bytes.unwrap_or(self.disk_write_bytes);
        self.api_writes = changes.api_writes.unwrap_or(self.api_writes);
    }
}

fn limits(text: &str, id: &str) -> Result<Limits> {
    let Config {
        mut defaults,
        exceptions,
    } = serde_saphyr::from_str(text)?;
    for (component, exception) in exceptions {
        if exception.reason.trim().is_empty() {
            return Err(format!("empty reason for {component}").into());
        }
        if component == id {
            defaults.at_rest.apply(exception.at_rest);
            defaults.at_work.apply(exception.at_work);
        }
    }
    if !defaults.at_rest.valid() || !defaults.at_work.valid() {
        return Err("limits must be finite and nonnegative".into());
    }
    Ok(defaults)
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Network {
    rx_bytes: f64,
    tx_bytes: f64,
}

pub(crate) type Networks = BTreeMap<(PodKey, String), Network>;
type Devices = BTreeMap<(PodKey, String, String, String), f64>;
type Requests = BTreeMap<String, f64>;
type Totals = BTreeMap<PodKey, f64>;

struct Snapshot {
    at: Instant,
    network: Networks,
    disk: Devices,
    api: Requests,
}

#[derive(Default)]
struct Window {
    elapsed: Duration,
    network: Totals,
    disk: Totals,
    api: f64,
}

fn delta(previous: f64, current: f64) -> f64 {
    if current < previous {
        current
    } else {
        current - previous
    }
}

fn writes(previous: &Requests, current: &Requests) -> f64 {
    current
        .iter()
        .map(|(labels, &value)| delta(previous.get(labels).copied().unwrap_or_default(), value))
        .sum()
}

impl Window {
    fn record(&mut self, previous: &mut Snapshot, current: Snapshot) {
        self.elapsed += current.at.duration_since(previous.at);
        previous.at = current.at;
        self.api += writes(&previous.api, &current.api);
        previous.api = current.api;
        // Keep the last reading when a Pod or device misses a scrape.
        for (key, network) in current.network {
            let total = self.network.entry(key.0.clone()).or_default();
            let old = previous.network.entry(key).or_default();
            *total += delta(old.rx_bytes, network.rx_bytes) + delta(old.tx_bytes, network.tx_bytes);
            *old = network;
        }
        for (key, value) in current.disk {
            let total = self.disk.entry(key.0.clone()).or_default();
            let old = previous.disk.insert(key, value).unwrap_or_default();
            *total += delta(old, value);
        }
    }

    fn totals(&self, baseline: f64) -> Counters<f64> {
        Counters {
            network_bytes: self.network.values().sum(),
            disk_write_bytes: self.disk.values().sum(),
            api_writes: baseline
                .mul_add(-self.elapsed.as_secs_f64(), self.api)
                .max(0.0),
        }
    }

    fn rates(&self, baseline: f64) -> Counters<f64> {
        let totals = self.totals(baseline);
        let factor = 3600.0 / self.elapsed.as_secs_f64();
        Counters {
            network_bytes: totals.network_bytes * factor,
            disk_write_bytes: totals.disk_write_bytes * factor,
            api_writes: totals.api_writes * factor,
        }
    }
}

pub(crate) struct Load {
    limits: Limits,
    baseline: f64,
    previous: Option<Snapshot>,
    window: Window,
}

impl Load {
    pub(crate) async fn baseline(client: &Client, id: &str) -> Result<Self> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/load.yaml");
        let limits = fs::read_to_string(&path)
            .map_err(Into::into)
            .and_then(|text| limits(&text, id))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let first = requests(client).await?;
        let start = Instant::now();
        sleep(Duration::from_secs(30)).await;
        let last = requests(client).await?;
        Ok(Self {
            limits,
            baseline: writes(&first, &last) / start.elapsed().as_secs_f64(),
            previous: None,
            window: Window::default(),
        })
    }

    pub(crate) async fn sample(&mut self, client: &Client, scope: &Scope<'_>) -> Result<Samples> {
        let at = Instant::now();
        let ((samples, mut network), pods, disk, api) = tokio::try_join!(
            scope.samples(client),
            network_pods(client),
            devices(client, scope),
            requests(client),
        )?;
        network.retain(|(_, uid), _| pods.contains(uid));
        let current = Snapshot {
            at,
            network,
            disk,
            api,
        };
        if let Some(previous) = &mut self.previous {
            self.window.record(previous, current);
        } else {
            self.previous = Some(current);
        }
        Ok(samples)
    }

    pub(crate) async fn check(
        mut self,
        client: &Client,
        scope: &Scope<'_>,
        id: &str,
        work: impl Future<Output = Result>,
    ) -> Result {
        let mut errors = Vec::new();
        if self.previous.take().is_some() {
            let rest = std::mem::take(&mut self.window);
            let idle = rest.rates(self.baseline);
            print_load(id, "atRest (/h)", idle);
            errors.extend(overruns(id, "atRest", &rest, idle, self.limits.at_rest));
        }
        let first = self.sample(client, scope).await.err();
        let result = sample_during(work, INTERVAL, async || self.sample(client, scope).await).await;
        let last = self.sample(client, scope).await.err();
        if let Err(error) = result {
            errors.push(error.to_string());
        }
        if first.is_none() && last.is_none() {
            let busy = self.window.totals(self.baseline);
            print_load(id, "atWork (total)", busy);
            errors.extend(overruns(
                id,
                "atWork",
                &self.window,
                busy,
                self.limits.at_work,
            ));
        }
        for (edge, error) in [("first", first), ("last", last)] {
            if let Some(error) = error {
                errors.push(format!("measuring {id} atWork ({edge} scrape): {error}"));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("\n").into())
        }
    }
}

async fn sample_during(
    work: impl Future<Output = Result>,
    interval: Duration,
    mut sample: impl AsyncFnMut() -> Result<Samples>,
) -> Result {
    tokio::pin!(work);
    loop {
        tokio::select! {
            result = &mut work => return result,
            () = async {
                sleep(interval).await;
                // The next successful scrape spans any missed interval.
                drop(sample().await);
            } => {}
        }
    }
}

#[expect(
    clippy::print_stdout,
    reason = "nextest saves the load with the trial output"
)]
fn print_load(id: &str, phase: &str, values: Counters<f64>) {
    println!(
        "{id} {phase} networkBytes={:.2} diskWriteBytes={:.2} apiWrites={:.2}",
        values.network_bytes, values.disk_write_bytes, values.api_writes,
    );
}

fn top(totals: &Totals) -> String {
    totals
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or_else(|| "-".to_owned(), |((ns, name), _)| format!("{ns}/{name}"))
}

fn overruns(
    id: &str,
    name: &str,
    window: &Window,
    values: Counters<f64>,
    limits: Counters<f64>,
) -> Vec<String> {
    let unit = if name == "atRest" { "/h" } else { "" };
    [
        (
            "networkBytes",
            values.network_bytes,
            limits.network_bytes,
            top(&window.network),
        ),
        (
            "diskWriteBytes",
            values.disk_write_bytes,
            limits.disk_write_bytes,
            top(&window.disk),
        ),
        (
            "apiWrites",
            values.api_writes,
            limits.api_writes,
            "cluster-wide".to_owned(),
        ),
    ]
    .into_iter()
    .filter(|(_, value, limit, _)| value > limit)
    .map(|(counter, value, limit, pod)| {
        format!("{id} {name} {counter} pod={pod} measured={value:.2}{unit} limit={limit}{unit}")
    })
    .collect()
}

async fn network_pods(client: &Client) -> Result<BTreeSet<String>> {
    let pods = Api::<Pod>::all(client.clone())
        .list(&ListParams::default())
        .await?;
    Ok(pods.items.iter().filter_map(network_uid).collect())
}

fn network_uid(pod: &Pod) -> Option<String> {
    if pod.spec.as_ref()?.host_network == Some(true) {
        return None;
    }
    pod.uid()
}

async fn metrics(client: &Client, path: &str) -> Result<String> {
    let request = Request::get(path).body(Vec::new())?;
    client
        .request_text(request)
        .await
        .map_err(|e| format!("GET {path}: {e}").into())
}

fn series(text: &str, metric: &str, mut visit: impl FnMut(&str, f64)) -> Result {
    let mut found = false;
    for line in text.lines() {
        let Some(rest) = line.strip_prefix(metric).and_then(|s| s.strip_prefix('{')) else {
            continue;
        };
        let (labels, fields) = rest
            .rsplit_once('}')
            .ok_or_else(|| format!("invalid {metric} labels"))?;
        // The field after the counter is an optional timestamp.
        let value = fields
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| format!("invalid {metric} counter"))?;
        found = true;
        visit(labels, value);
    }
    if !found {
        return Err(format!("missing {metric}").into());
    }
    Ok(())
}

fn label<'a>(labels: &'a str, key: &str) -> &'a str {
    labels
        .split(',')
        .find_map(|pair| {
            let (name, value) = pair.trim().split_once('=')?;
            (name == key).then(|| value.trim_matches('"'))
        })
        .unwrap_or_default()
}

async fn requests(client: &Client) -> Result<Requests> {
    api_writes(&metrics(client, "/metrics").await?)
}

fn api_writes(text: &str) -> Result<Requests> {
    let mut requests = Requests::new();
    series(text, "apiserver_request_total", |labels, value| {
        if matches!(
            label(labels, "verb"),
            "POST" | "PUT" | "PATCH" | "DELETE" | "APPLY"
        ) {
            requests.insert(labels.to_owned(), value);
        }
    })?;
    Ok(requests)
}

async fn devices(client: &Client, scope: &Scope<'_>) -> Result<Devices> {
    let mut disk = Devices::new();
    for node in scope.nodes() {
        let path = format!("/api/v1/nodes/{node}/proxy/metrics/cadvisor");
        let text = metrics(client, &path).await?;
        disk.extend(disk_writes(&text, |key| scope.includes(key))?);
    }
    Ok(disk)
}

fn disk_writes(text: &str, includes: impl Fn(&PodKey) -> bool) -> Result<Devices> {
    let mut disk = Devices::new();
    series(text, "container_fs_writes_bytes_total", |labels, value| {
        let container = label(labels, "container");
        if container.is_empty() {
            return;
        }
        let pod = (
            label(labels, "namespace").to_owned(),
            label(labels, "pod").to_owned(),
        );
        if includes(&pod) {
            let id = label(labels, "id");
            let device = label(labels, "device");
            disk.insert(
                (pod, container.to_owned(), id.to_owned(), device.to_owned()),
                value,
            );
        }
    })?;
    // cAdvisor labels each counter by device. Use /dev/sda over /dev/sda1
    // for the same container. Sum the partitions if the disk is absent.
    let mut partitions = Vec::new();
    for key in disk.keys() {
        let (pod, container, id, device) = key;
        if let Some(parent) = parent_disk(device)
            && disk.contains_key(&(
                pod.clone(),
                container.clone(),
                id.clone(),
                parent.to_owned(),
            ))
        {
            partitions.push(key.clone());
        }
    }
    for key in partitions {
        disk.remove(&key);
    }
    Ok(disk)
}

fn parent_disk(device: &str) -> Option<&str> {
    let base = device.trim_end_matches(|c: char| c.is_ascii_digit());
    if base == device {
        return None;
    }
    if let Some(disk) = base.strip_suffix('p')
        && disk.ends_with(|c: char| c.is_ascii_digit())
    {
        return Some(disk);
    }
    let name = base.rsplit('/').next()?;
    ["sd", "vd", "xvd", "hd"]
        .into_iter()
        .any(|prefix| {
            name.strip_prefix(prefix)
                .is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase()))
        })
        .then_some(base)
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::core::v1::PodSpec;

    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
    }

    #[test]
    fn cadvisor_uses_named_containers_and_skips_only_covered_partitions() {
        // DataDog/datadog-agent, kubelet/testdata/cadvisor_metrics_post_1_16.txt.
        let text = r#"container_fs_writes_bytes_total{container="datadog-agent",device="/dev/sda",id="/kubepods/podb2a9216f-557b-45de-8305-18c01e3a598a/a27eeae6b6d388f14684fc1a804ef6acaabeee013723df47f5038377fbaf5ef1",image="docker.io/datadog/agent:7.15.0-rc.8",name="a27eeae6b6d388f14684fc1a804ef6acaabeee013723df47f5038377fbaf5ef1",namespace="default",pod="agent-nsvs4"} 7.2196096e+07 1572450197849"#;
        let partition = text.replace("/dev/sda", "/dev/sda1");
        let other = text.replace("/dev/sda", "/dev/sdb1");
        let group = text.replace("container=\"datadog-agent\"", "container=\"\"");
        let text = format!("{partition}\n{other}\n{text}\n{group}");
        let disk = disk_writes(&text, |key| key.1 == "agent-nsvs4").unwrap();
        close(disk.values().sum(), 144_392_192.0);
        assert_eq!(parent_disk("/dev/nvme0n1p2"), Some("/dev/nvme0n1"));
        assert_eq!(parent_disk("/dev/nvme0n1"), None);
        assert_eq!(parent_disk("/dev/dm-1"), None);
    }

    #[test]
    fn api_counts_only_write_verbs_and_subtracts_the_baseline_rate() {
        // DataDog/integrations-core, kube_apiserver_metrics/tests/fixtures/metrics_1.28.0.txt.
        let text = r#"apiserver_request_total{code="200",component="apiserver",dry_run="",group="",resource="configmaps",scope="cluster",subresource="",verb="WATCH",version="v1"} 43
apiserver_request_total{code="200",component="apiserver",dry_run="",group="",resource="configmaps",scope="resource",subresource="",verb="PUT",version="v1"} 6181
apiserver_request_total{code="200",component="apiserver",dry_run="",group="",resource="endpoints",scope="resource",subresource="",verb="DELETE",version="v1"} 1
apiserver_request_total{code="200",component="apiserver",dry_run="",group="",resource="events",scope="resource",subresource="",verb="PATCH",version="v1"} 29
apiserver_request_total{code="200",component="apiserver",dry_run="",group="flowcontrol.apiserver.k8s.io",resource="flowschemas",scope="resource",subresource="status",verb="APPLY",version="v1beta3"} 14
apiserver_request_total{code="201",component="apiserver",dry_run="",group="",resource="configmaps",scope="resource",subresource="",verb="POST",version="v1"} 18"#;
        let window = Window {
            api: writes(&Requests::new(), &api_writes(text).unwrap()),
            elapsed: Duration::from_mins(30),
            ..Window::default()
        };
        close(window.totals(1.0).api_writes, 4443.0);
        close(window.rates(1.0).api_writes, 8886.0);
        close(window.totals(4.0).api_writes, 0.0);
        close(window.rates(4.0).api_writes, 0.0);
    }

    #[tokio::test]
    async fn missed_scrape_allows_recovery_and_keeps_the_check_error() {
        let recovered = std::cell::Cell::new(false);
        let work = async {
            while !recovered.get() {
                tokio::task::yield_now().await;
            }
            Err("check failed".into())
        };
        let mut missed = false;
        let check = sample_during(work, Duration::ZERO, async || {
            if !missed {
                missed = true;
                return Err("scrape failed".into());
            }
            recovered.set(true);
            Ok(Samples::new())
        });
        let result = tokio::time::timeout(Duration::from_secs(1), check)
            .await
            .unwrap();
        assert_eq!(result.unwrap_err().to_string(), "check failed");
    }

    #[test]
    fn host_network_has_no_pod_traffic() {
        let mut pod = Pod::default();
        pod.metadata.uid = Some("uid".to_owned());
        pod.spec = Some(PodSpec {
            host_network: Some(true),
            ..PodSpec::default()
        });
        assert_eq!(network_uid(&pod), None);
        pod.spec = Some(PodSpec::default());
        assert_eq!(network_uid(&pod).as_deref(), Some("uid"));
    }

    #[test]
    fn resets_and_short_lived_pods_contribute_their_observed_bytes() {
        let start = Instant::now();
        let pod = ("ns".to_owned(), "controller".to_owned());
        let key = (pod.clone(), "uid".to_owned());
        let disk = (
            pod.clone(),
            "app".to_owned(),
            "id".to_owned(),
            "/dev/vda".to_owned(),
        );
        let snapshot = |seconds, rx_bytes, tx_bytes, bytes| Snapshot {
            at: start + Duration::from_secs(seconds),
            network: [(key.clone(), Network { rx_bytes, tx_bytes })].into(),
            disk: [(disk.clone(), bytes)].into(),
            api: Requests::new(),
        };
        let mut previous = snapshot(0, 100.0, 50.0, 900.0);
        let mut middle = snapshot(10, 5.0, 200.0, 20.0);
        let job = ("ns".to_owned(), "job".to_owned());
        middle.network.insert(
            (job.clone(), "new".to_owned()),
            Network {
                rx_bytes: 70.0,
                tx_bytes: 6.0,
            },
        );
        let last = snapshot(20, 8.0, 201.0, 40.0);
        let mut window = Window::default();
        window.record(&mut previous, middle);
        window.record(&mut previous, last);
        close(window.network[&pod], 159.0);
        close(window.network[&job], 76.0);
        close(window.disk[&pod], 40.0);
        close(window.totals(0.0).network_bytes, 235.0);
        close(window.totals(0.0).disk_write_bytes, 40.0);
        close(window.rates(0.0).network_bytes, 42_300.0);
        close(window.rates(0.0).disk_write_bytes, 7200.0);
        let mut work = Window::default();
        let mut next = snapshot(30, 8.0, 201.0, 40.0);
        next.network.insert(
            (job.clone(), "new".to_owned()),
            Network {
                rx_bytes: 71.0,
                tx_bytes: 6.0,
            },
        );
        work.record(&mut previous, next);
        close(work.network[&job], 1.0);
    }

    const CONFIG: &str = r"
defaults:
  atRest: { networkBytes: 2, diskWriteBytes: 3, apiWrites: 4 }
  atWork: { networkBytes: 5, diskWriteBytes: 6, apiWrites: 7 }
exceptions:
  logger:
    reason: stores logs
    atWork: { diskWriteBytes: 12 }
";

    #[test]
    fn only_the_documented_component_and_window_get_the_exception() {
        let window = Window {
            elapsed: Duration::from_mins(30),
            disk: [
                (("ns".into(), "a".into()), 4.0),
                (("ns".into(), "b".into()), 8.0),
            ]
            .into(),
            api: 8.0,
            ..Window::default()
        };
        let totals = window.totals(0.0);
        let logger = limits(CONFIG, "logger").unwrap();
        assert_eq!(
            overruns("logger", "atWork", &window, totals, logger.at_work),
            ["logger atWork apiWrites pod=cluster-wide measured=8.00 limit=7"]
        );
        let rates = window.rates(0.0);
        assert_eq!(
            overruns("logger", "atRest", &window, rates, logger.at_rest),
            [
                "logger atRest diskWriteBytes pod=ns/b measured=24.00/h limit=3/h",
                "logger atRest apiWrites pod=cluster-wide measured=16.00/h limit=4/h",
            ]
        );
        let other = limits(CONFIG, "other").unwrap();
        assert_eq!(
            overruns("other", "atWork", &window, totals, other.at_work),
            [
                "other atWork diskWriteBytes pod=ns/b measured=12.00 limit=6",
                "other atWork apiWrites pod=cluster-wide measured=8.00 limit=7",
            ]
        );
        assert!(limits(&CONFIG.replace("stores logs", "'  '"), "other").is_err());
        assert!(limits(&CONFIG.replace("12 }", "12, typo: 1 }"), "logger").is_err());
    }
}
