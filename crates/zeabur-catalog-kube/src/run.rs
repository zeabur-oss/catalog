//! Reconcile an engine plan until its steps and checks are ready.

use std::collections::BTreeMap;
use std::fmt;
use std::future::pending;
use std::sync::Arc;

use futures_util::stream::{BoxStream, SelectAll, select_all};
use futures_util::{StreamExt as _, TryStreamExt as _};
use k8s_openapi::Resource as _;
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use k8s_openapi::jiff::Timestamp;
use k8s_openapi::kube_aggregator::pkg::apis::apiregistration::v1::APIService;
use kube::runtime::watcher::{self, Event};
use kube_core::{ApiResource, DynamicObject};
use tokio::time::{Instant, timeout_at};
use zeabur_catalog_engine::apply::{self, Applied, ApplyError};
use zeabur_catalog_engine::cluster::ClusterError;
use zeabur_catalog_engine::facts::{Facts, facts};
use zeabur_catalog_engine::inputs::Values;
use zeabur_catalog_engine::objects::{CHART_NAMESPACE, HelmChart, HelmChartConfig};
use zeabur_catalog_engine::plan::{Action, Plan, PlanError, Request, StepPlan, World};
use zeabur_catalog_engine::progress::{Progress, health_resource};
use zeabur_catalog_engine::snapshot::Snapshot;
use zeabur_catalog_engine::steps::{self, Download, Manifests};
use zeabur_catalog_engine::template::RenderError;

use crate::{KubeCluster, failure};

/// The inputs and deadline of an install or removal.
pub struct Run<'a> {
    /// The catalog release.
    pub snapshot: &'a Snapshot,
    /// The person's layer.
    pub given: &'a Values,
    /// Reads the bytes of a manifest once per URL in this run.
    pub manifests: &'a (dyn Fn(&Download) -> Result<Vec<u8>, String> + Sync),
    /// When to stop.
    pub deadline: Instant,
    /// Require health checks to pass.
    pub health: bool,
    /// Wait for each ACME issuer to register its account. A cluster that cannot reach the ACME
    /// server turns this off.
    pub acme_registration: bool,
    /// Called after each step that writes to the cluster.
    pub on_step: Option<fn(&StepPlan, &Applied)>,
}

impl fmt::Debug for Run<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Run")
            .field("catalog", &self.snapshot.index.catalog.version)
            .field("deadline", &self.deadline)
            .field("health", &self.health)
            .field("acme_registration", &self.acme_registration)
            .finish_non_exhaustive()
    }
}

/// Why an operation stopped.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RunError {
    /// A call to the cluster failed.
    #[error(transparent)]
    Cluster(#[from] ClusterError),
    /// The engine could not make a plan.
    #[error(transparent)]
    Plan(#[from] PlanError),
    /// The engine could not write a step.
    #[error(transparent)]
    Apply(#[from] ApplyError),
    /// A manifest could not be read or verified.
    #[error("cannot read manifest {url}: {detail}")]
    Manifest {
        /// The manifest URL.
        url: String,
        /// The read or verification error.
        detail: String,
    },
    /// A plan step or health check failed.
    #[error("{0}")]
    Progress(String),
    /// The operation did not finish by the deadline.
    #[error("deadline reached while {0}")]
    Deadline(String),
    /// A watch could not read objects.
    #[error("cannot watch {what}: {error}")]
    Watch {
        /// The resource that the operation watches.
        what: String,
        /// The watch error.
        error: String,
    },
    /// The template could not render.
    #[error(transparent)]
    Render(#[from] RenderError),
    /// A template object or input could not be prepared.
    #[error("{0}")]
    Template(String),
}

/// Installs the component and its dependencies.
///
/// # Errors
///
/// A manifest, cluster call, plan or write fails, or readiness does not pass by the deadline.
pub async fn install(
    cluster: &KubeCluster,
    run: &Run<'_>,
    component: &str,
) -> Result<Plan, RunError> {
    reconcile(cluster, run, component, Action::Install).await
}

/// Removes the component and returns the plan with its leftovers.
///
/// # Errors
///
/// A manifest, cluster call, plan or write fails, or removal does not finish by the deadline.
pub async fn remove(
    cluster: &KubeCluster,
    run: &Run<'_>,
    component: &str,
) -> Result<Plan, RunError> {
    reconcile(cluster, run, component, Action::Remove).await
}

async fn reconcile(
    cluster: &KubeCluster,
    run: &Run<'_>,
    component: &str,
    action: Action,
) -> Result<Plan, RunError> {
    let mut state = format!("planning {action:?} of {component}");
    let mut manifests = None;
    let mut watches: Option<(Vec<Target>, SelectAll<Watch>)> = None;
    loop {
        let (plan, facts) = timeout_at(run.deadline, async {
            let facts = facts(cluster).await?;
            let labels = BTreeMap::new();
            let extra = BTreeMap::new();
            let mut world = World::new(
                run.snapshot,
                &facts,
                &labels,
                &extra,
                &|_, _, _, _| None,
                Timestamp::now(),
            );
            if !run.health {
                world = world.without_health_checks();
            }
            if !run.acme_registration {
                world = world.without_acme_registration();
            }
            if manifests.is_none() {
                manifests = Some(downloads(run, &world.downloads(action, component)?)?);
            }
            let request = Request {
                action,
                component,
                given: run.given,
                manifests: manifests.get_or_insert_with(Manifests::new),
                take_over: &[],
            };
            let plan = world.plan(cluster, &request, &mut random).await?;
            Ok::<_, RunError>((plan, facts))
        })
        .await
        .map_err(|_elapsed| RunError::Deadline(state.clone()))??;

        if let Some(missing) = &plan.missing {
            return Err(ApplyError::Missing(missing.clone()).into());
        }
        if plan.done {
            return Ok(plan);
        }
        check_failures(cluster, run.deadline, &plan).await?;
        state = plan_state(&plan, component);
        if Instant::now() >= run.deadline {
            return Err(RunError::Deadline(state));
        }
        let applied = apply::apply_next(&cluster.writing_until(run.deadline), &plan).await?;
        if let Some(step) = applied.step.and_then(|index| plan.steps.get(index)) {
            if let Some(on_step) = run.on_step {
                on_step(step, &applied);
            }
            watches = None;
            continue;
        }

        let targets = targets(&plan, &facts, run);
        if let Some((previous, streams)) = &mut watches
            && *previous == targets
        {
            timeout_at(run.deadline, wait_for_change(streams))
                .await
                .map_err(|_elapsed| RunError::Deadline(state.clone()))??;
        } else {
            let streams = timeout_at(
                run.deadline,
                initialize(
                    targets.iter().map(|target| arm(cluster, target)),
                    INITIAL_LISTS,
                ),
            )
            .await
            .map_err(|_elapsed| RunError::Deadline(state.clone()))??;
            // Replan after the initial lists so a change between the plan and the lists is seen.
            watches = Some((targets, select_all(streams)));
        }
    }
}

fn downloads(run: &Run<'_>, downloads: &[Download]) -> Result<Manifests, RunError> {
    let mut verified = Manifests::new();
    let mut digests = BTreeMap::new();
    for download in downloads {
        let manifest_error = |detail| RunError::Manifest {
            url: download.url.clone(),
            detail,
        };
        if let Some(digest) = digests.insert(&download.url, &download.sha256) {
            if digest != &download.sha256 {
                return Err(manifest_error(
                    "the catalog lists two digests for the same URL".to_owned(),
                ));
            }
            continue;
        }
        let bytes = (run.manifests)(download).map_err(manifest_error)?;
        let text = steps::verify(download, bytes).map_err(manifest_error)?;
        verified.insert(download.url.clone(), Arc::from(text));
    }
    Ok(verified)
}

pub(crate) fn random(bytes: &mut [u8]) -> Result<(), String> {
    getrandom::fill(bytes).map_err(|e| e.to_string())
}

async fn check_failures(
    cluster: &KubeCluster,
    deadline: Instant,
    plan: &Plan,
) -> Result<(), RunError> {
    for step in &plan.steps {
        if let Progress::Failed(reason) = &step.progress {
            let why = timeout_at(deadline, failure::explain(cluster, step))
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| reason.clone());
            return Err(RunError::Progress(format!(
                "step {}/{} failed: {why}",
                step.component, step.release
            )));
        }
    }
    for check in &plan.checks {
        if let Progress::Failed(reason) = &check.progress {
            return Err(RunError::Progress(format!(
                "check {}/{} failed: {reason}",
                check.component, check.name
            )));
        }
    }
    Ok(())
}

fn plan_state(plan: &Plan, component: &str) -> String {
    let mut states = Vec::new();
    if let Some(step) = plan
        .steps
        .iter()
        .find(|step| step.progress != Progress::Ready)
    {
        states.push(format!(
            "step {}/{} is {}",
            step.component,
            step.release,
            progress(&step.progress)
        ));
    }
    for check in plan.checks.iter().filter(|c| c.progress != Progress::Ready) {
        states.push(format!(
            "check {}/{} is {}",
            check.component,
            check.name,
            progress(&check.progress)
        ));
    }
    if states.is_empty() {
        return format!("finishing {component}");
    }
    format!("finishing {component} ({})", states.join(", "))
}

fn progress(progress: &Progress) -> String {
    match progress {
        Progress::Pending => "pending".to_owned(),
        Progress::Waiting(on) => format!("waiting for {on}"),
        Progress::Ready => "ready".to_owned(),
        Progress::Failed(reason) => reason.clone(),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Target {
    resource: ApiResource,
    namespace: Option<String>,
    name: Option<String>,
}

fn targets(plan: &Plan, facts: &Facts, run: &Run<'_>) -> Vec<Target> {
    let mut targets = Vec::new();
    let mut add = |resource, namespace, name| {
        let target = Target {
            resource,
            namespace,
            name,
        };
        if !targets.contains(&target) {
            targets.push(target);
        }
    };

    let mut discovery = false;
    if let Some(step) = plan.steps.iter().find(|s| s.progress != Progress::Ready) {
        for write in &step.writes {
            let Some(place) = &write.place else {
                discovery = true;
                continue;
            };
            let resource = &place.resource;
            add(
                resource.clone(),
                place.namespace.clone(),
                Some(place.name.clone()),
            );
            if resource.group == HelmChart::GROUP {
                if resource.kind == HelmChartConfig::KIND {
                    add(
                        ApiResource::erase::<HelmChart>(&()),
                        Some(CHART_NAMESPACE.to_owned()),
                        Some(place.name.clone()),
                    );
                }
                if matches!(
                    resource.kind.as_str(),
                    HelmChart::KIND | HelmChartConfig::KIND
                ) {
                    add(
                        ApiResource::erase::<Job>(&()),
                        Some(CHART_NAMESPACE.to_owned()),
                        None,
                    );
                }
            }
        }
    }

    for check in plan.checks.iter().filter(|c| c.progress != Progress::Ready) {
        let Some(file) = run.snapshot.components.get(&check.component) else {
            continue;
        };
        let Some(health) = file
            .declaration
            .health
            .iter()
            .find(|h| h.name == check.name)
        else {
            continue;
        };
        let Some(served) = health_resource(&health.resource, &facts.served) else {
            discovery = true;
            continue;
        };
        let namespace = if served.namespaced {
            health.resource.namespace.clone().or_else(|| {
                file.declaration
                    .releases
                    .first()?
                    .namespace()
                    .map(str::to_owned)
            })
        } else {
            None
        };
        let resource = ApiResource {
            group: served.group.clone(),
            version: served.version.clone(),
            api_version: health.resource.api_version.clone(),
            kind: served.kind.clone(),
            plural: served.resource.clone(),
        };
        add(resource, namespace, health.resource.name.clone());
    }
    if discovery {
        add(
            ApiResource::erase::<CustomResourceDefinition>(&()),
            None,
            None,
        );
        add(ApiResource::erase::<APIService>(&()), None, None);
    }
    targets
}

type Watch = BoxStream<'static, Result<Event<DynamicObject>, RunError>>;

// As in template waits, cap concurrent initial reads. Once InitDone arrives the live
// stream moves into the result and frees its slot for the next target.
const INITIAL_LISTS: usize = 16;

async fn initialize<T, E>(
    reads: impl Iterator<Item = impl Future<Output = Result<T, E>>>,
    limit: usize,
) -> Result<Vec<T>, E> {
    futures_util::stream::iter(reads)
        .buffer_unordered(limit)
        .try_collect()
        .await
}

async fn arm(cluster: &KubeCluster, target: &Target) -> Result<Watch, RunError> {
    let mut config = watcher::Config::default();
    if let Some(name) = &target.name {
        config = config.fields(&format!("metadata.name={name}"));
    }
    let api = cluster.api(&target.resource, target.namespace.as_deref());
    let what = api.resource_url().to_owned();
    let mut stream = watcher::watcher(api, config)
        .map_err(move |error| RunError::Watch {
            what: what.clone(),
            error: error.to_string(),
        })
        .boxed();
    while let Some(event) = stream.try_next().await? {
        if matches!(event, Event::InitDone) {
            break;
        }
    }
    Ok(stream)
}

async fn wait_for_change(streams: &mut SelectAll<Watch>) -> Result<(), RunError> {
    while let Some(event) = streams.try_next().await? {
        match event {
            Event::Apply(_) | Event::Delete(_) | Event::InitDone => return Ok(()),
            Event::Init | Event::InitApply(_) => {}
        }
    }
    pending().await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_deadline_keeps_confirmed_writes_and_the_step_can_be_retried() {
        use zeabur_catalog_engine::plan::{Op, Place, Write};

        let mut stall = true;
        let service = tower::service_fn(move |request: http::Request<kube::client::Body>| {
            let second = request.uri().path().ends_with("/second");
            let dry = request
                .uri()
                .query()
                .is_some_and(|q| q.contains("dryRun=All"));
            let wait = second && !dry && std::mem::take(&mut stall);
            async move {
                if wait {
                    pending::<()>().await;
                }
                let uid = if second { "uid-b" } else { "uid-a" };
                let body = serde_json::json!({"apiVersion":"batch/v1","kind":"Job","metadata":{"uid":uid,"resourceVersion":"7"}});
                Ok::<_, std::convert::Infallible>(http::Response::new(kube::client::Body::from(
                    body.to_string().into_bytes(),
                )))
            }
        });
        let cluster = KubeCluster::new(kube::Client::new(service, "demo"));
        let writes = ["first", "second"].map(|name| {
            let resource = ApiResource::erase::<Job>(&());
            let mut object = DynamicObject::new(name, &resource);
            object.metadata.namespace = Some("demo".to_owned());
            Write {
                place: Some(Place {
                    resource,
                    name: name.to_owned(),
                    namespace: object.metadata.namespace.clone(),
                }),
                namespace: object.metadata.namespace.clone(),
                op: Op::Apply { force: false },
                object,
                warnings: vec![],
            }
        });
        let plan = Plan {
            action: Action::Install,
            components: vec!["demo".to_owned()],
            steps: vec![StepPlan {
                component: "demo".to_owned(),
                release: "jobs".to_owned(),
                progress: Progress::Pending,
                writes: writes.into(),
            }],
            checks: vec![],
            warnings: vec![],
            settings: vec![],
            secrets: vec![],
            leftovers: vec![],
            done: false,
            held: false,
            missing: None,
            ours: false,
        };
        let attempt = || async {
            apply::apply_next(
                &cluster.writing_until(Instant::now() + Duration::from_secs(1)),
                &plan,
            )
            .await
        };
        let error = attempt().await.unwrap_err();
        assert!(error.to_string().contains("deadline"), "{error}");
        let ApplyError::Stopped(stop) = error else {
            panic!("lost the confirmed writes: {error}");
        };
        assert!(stop.uncertain());
        assert_eq!(stop.place.name, "second");
        let retry = attempt().await.unwrap();
        assert_eq!(retry.written[0].written.uid.as_deref(), Some("uid-a"));
        assert_eq!(retry.written[1].written.uid.as_deref(), Some("uid-b"));
        assert_eq!(stop.written, retry.written[..1]);
    }

    // Each initial LIST takes at least 5 ms. Close the HTTP connection after the response
    // so every accepted socket represents one request.
    async fn delayed_lists(listener: TcpListener, peak: Arc<AtomicUsize>) {
        let active = Arc::new(AtomicUsize::new(0));
        while let Ok((socket, _)) = listener.accept().await {
            let active = Arc::clone(&active);
            let peak = Arc::clone(&peak);
            tokio::spawn(async move {
                let mut lines = BufReader::new(socket).lines();
                while let Some(line) = lines.next_line().await.unwrap() {
                    if line.is_empty() {
                        break;
                    }
                }
                peak.fetch_max(
                    active.fetch_add(1, Ordering::Relaxed) + 1,
                    Ordering::Relaxed,
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
                active.fetch_sub(1, Ordering::Relaxed);
                let body = r#"{"apiVersion":"batch/v1","kind":"JobList","metadata":{"resourceVersion":"1"},"items":[]}"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                lines
                    .into_inner()
                    .into_inner()
                    .write_all(response.as_bytes())
                    .await
                    .unwrap();
            });
        }
    }

    #[tokio::test]
    async fn initialization_caps_pending_lists_and_keeps_every_stream() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let uri = format!("http://{}", listener.local_addr().unwrap())
            .parse()
            .unwrap();
        let config = kube::Config::new(uri);
        let cluster = KubeCluster::new(kube::Client::try_from(config).unwrap());
        let peak = Arc::new(AtomicUsize::new(0));
        let server = tokio::spawn(delayed_lists(listener, Arc::clone(&peak)));
        for count in [4, 64] {
            let targets: Vec<_> = (0..count)
                .map(|i| Target {
                    resource: ApiResource::erase::<Job>(&()),
                    namespace: Some("test".to_owned()),
                    name: Some(format!("job-{i}")),
                })
                .collect();
            for limit in [count, INITIAL_LISTS] {
                peak.store(0, Ordering::Relaxed);
                let start = Instant::now();
                let reads = targets.iter().map(|target| arm(&cluster, target));
                let streams =
                    tokio::time::timeout(Duration::from_secs(10), initialize(reads, limit))
                        .await
                        .unwrap()
                        .unwrap();
                assert_eq!(streams.len(), count);
                let high = peak.load(Ordering::Relaxed);
                assert!((1..=limit).contains(&high));
                println!(
                    "{count} targets, limit {limit}, peak {high}, elapsed {:?}",
                    start.elapsed()
                );
            }
        }
        server.abort();
    }

    #[tokio::test]
    async fn a_failed_list_does_not_wait_for_the_others() {
        let reads = (0..2).map(|i| async move {
            if i == 0 {
                pending::<()>().await;
            }
            Err::<(), _>("failed")
        });
        let result =
            tokio::time::timeout(Duration::from_secs(1), initialize(reads, INITIAL_LISTS)).await;
        assert_eq!(result.unwrap().unwrap_err(), "failed");
    }
}
