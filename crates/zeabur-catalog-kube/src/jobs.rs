//! Installs a component through the component Jobs of the engine, as Zeabur does.

use std::collections::BTreeMap;
use std::time::Duration;

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::{Namespace, Pod, ServiceAccount};
use k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleRef, Subject};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use kube::Api;
use kube::api::{ListParams, Patch, PatchParams};
use kube::runtime::wait::await_condition;
use kube_core::{ApiResource, DynamicObject};
use tokio::time::{Instant, sleep, timeout_at};
use zeabur_catalog_engine::job::{JobTarget, Outcome, Started, start};
use zeabur_catalog_engine::objects::FIELD_MANAGER;
use zeabur_catalog_engine::plan::{Action, Request, World};
use zeabur_catalog_engine::progress::Progress;

use crate::run::{downloads, random};
use crate::{KubeCluster, Run, RunError, until};

/// The namespace of the Jobs, as Zeabur's chart makes it.
pub(crate) const NAMESPACE: &str = "zeabur-components";
/// The ServiceAccount of the Jobs, as Zeabur's chart makes it.
pub(crate) const SERVICE_ACCOUNT: &str = "zeabur-component-job";

/// Installs `component` and the components it needs, each through its Job of `image`.
///
/// # Errors
///
/// A cluster call, the plan or a Job fails, or a Job does not finish by the deadline.
pub async fn install_by_jobs(
    cluster: &KubeCluster,
    run: &Run<'_>,
    component: &str,
    image: &str,
) -> Result<(), RunError> {
    access(cluster).await?;
    let target = JobTarget {
        namespace: NAMESPACE,
        service_account: SERVICE_ACCOUNT,
        image,
    };
    'plan: loop {
        let facts = zeabur_catalog_engine::facts::facts(cluster).await?;
        let (labels, extra) = (BTreeMap::new(), BTreeMap::new());
        let world = World::new(
            run.snapshot,
            &facts,
            &labels,
            &extra,
            &|_, _, _, _| None,
            Timestamp::now(),
        );
        let world = if run.acme_registration {
            world
        } else {
            world.without_acme_registration()
        };
        let manifests = downloads(run, &world.downloads(Action::Install, component)?)?;
        let request = Request {
            action: Action::Install,
            component,
            given: run.given,
            manifests: &manifests,
            take_over: &[],
        };
        let jobs = world
            .component_jobs(cluster, &request, &target, &mut random)
            .await?;
        for planned in &jobs {
            if let Started::Running(_) = start(cluster, planned, false).await? {
                finish(cluster, &planned.component, run.deadline).await?;
                continue 'plan;
            }
        }
        for planned in &jobs {
            complete(cluster, &planned.component, run.deadline).await?;
        }
        // The components it needs have checks too, which their Jobs do not wait for.
        for planned in jobs.iter().filter(|_| run.health) {
            healthy(cluster, run, &planned.component).await?;
        }
        return Ok(());
    }
}

/// Waits until the health checks of `component` pass, and fails on the first that fails. Each
/// poll reads discovery again: the Jobs may have installed the kinds the checks read.
async fn healthy(cluster: &KubeCluster, run: &Run<'_>, component: &str) -> Result<(), RunError> {
    let (labels, extra) = (BTreeMap::new(), BTreeMap::new());
    loop {
        let facts = zeabur_catalog_engine::facts::facts(cluster).await?;
        let world = World::new(
            run.snapshot,
            &facts,
            &labels,
            &extra,
            &|_, _, _, _| None,
            Timestamp::now(),
        );
        let checks = world.health(cluster, component).await?;
        if let Some((check, reason)) = checks.iter().find_map(|c| match &c.progress {
            Progress::Failed(reason) => Some((c, reason)),
            Progress::Ready | Progress::Pending | Progress::Waiting => None,
        }) {
            return Err(RunError::Progress(format!(
                "check {component}/{} failed: {reason}",
                check.name
            )));
        }
        if checks.iter().all(|c| c.progress == Progress::Ready) {
            return Ok(());
        }
        if Instant::now() >= run.deadline {
            return Err(RunError::Deadline(format!("checks of {component}")));
        }
        sleep(Duration::from_secs(2)).await;
    }
}

/// Removes `component` through its removal Job of `image`, which deletes its values Secrets.
///
/// Answers what stays, as a removal plan lists it: the component's `leftovers`, its release
/// namespaces, CRDs and the Job namespace.
///
/// # Errors
///
/// A cluster call, the plan or the Job fails, or the Job does not finish by the deadline.
pub async fn remove_by_jobs(
    cluster: &KubeCluster,
    run: &Run<'_>,
    component: &str,
    image: &str,
) -> Result<Vec<String>, RunError> {
    access(cluster).await?;
    let target = JobTarget {
        namespace: NAMESPACE,
        service_account: SERVICE_ACCOUNT,
        image,
    };
    loop {
        let facts = zeabur_catalog_engine::facts::facts(cluster).await?;
        let (labels, extra) = (BTreeMap::new(), BTreeMap::new());
        let world = World::new(
            run.snapshot,
            &facts,
            &labels,
            &extra,
            &|_, _, _, _| None,
            Timestamp::now(),
        );
        let world = if run.acme_registration {
            world
        } else {
            world.without_acme_registration()
        };
        let manifests = downloads(run, &world.downloads(Action::Remove, component)?)?;
        let request = Request {
            action: Action::Remove,
            component,
            given: run.given,
            manifests: &manifests,
            take_over: &[],
        };
        let planned = world
            .component_removal_job(cluster, &request, &target)
            .await?;
        match start(cluster, &planned, false).await? {
            Started::Running(_) => finish(cluster, component, run.deadline).await?,
            Started::Written(_) => break,
        }
    }
    complete(cluster, component, run.deadline).await?;
    let mut leftovers = vec![
        "customresourcedefinitions".to_owned(),
        format!("namespaces/{NAMESPACE}"),
        format!("clusterrolebindings/{SERVICE_ACCOUNT}"),
    ];
    if let Some(file) = run.snapshot.components.get(component) {
        leftovers.extend(file.declaration.leftovers.iter().cloned());
        leftovers.extend(
            (file.declaration.releases.iter())
                .filter_map(|r| r.namespace())
                .map(|n| format!("namespaces/{n}")),
        );
    }
    Ok(leftovers)
}

/// Waits until the Job of `component` that another caller started finishes, either way, or is
/// gone: a caller deletes its own Job when it cannot write the Job's objects.
async fn finish(cluster: &KubeCluster, component: &str, deadline: Instant) -> Result<(), RunError> {
    let resource = ApiResource::erase::<Job>(&());
    let name = zeabur_catalog_engine::job::job_name(component);
    let wait = await_condition(
        cluster.api(&resource, Some(NAMESPACE)),
        &name,
        |o: Option<&DynamicObject>| o.is_none_or(|o| finished(o).is_some()),
    );
    timeout_at(deadline, wait)
        .await
        .map_err(|_elapsed| RunError::Deadline(format!("Job {name}")))?
        .map_err(|e| RunError::Watch {
            what: format!("Job {name}"),
            error: e.to_string(),
        })?;
    Ok(())
}

/// Waits until the Job of `component` is Complete, or answers its outcome when it failed.
async fn complete(
    cluster: &KubeCluster,
    component: &str,
    deadline: Instant,
) -> Result<(), RunError> {
    let resource = ApiResource::erase::<Job>(&());
    let name = zeabur_catalog_engine::job::job_name(component);
    let job = until(cluster, &resource, Some(NAMESPACE), &name, deadline, |o| {
        finished(o).is_some()
    })
    .await?;
    if finished(&job) == Some(true) {
        return Ok(());
    }
    let outcome = timeout_at(deadline, outcome(cluster, &name))
        .await
        .map_err(|_elapsed| RunError::Deadline(format!("reading Job {name}")))??;
    Err(RunError::Progress(format!("Job {name}: {outcome:?}")))
}

/// `Some(true)` when the Job is Complete, `Some(false)` when it failed, `None` while it runs.
fn finished(object: &DynamicObject) -> Option<bool> {
    let job: Job = serde_json::to_value(object)
        .and_then(serde_json::from_value)
        .ok()?;
    let conditions = job.status?.conditions?;
    let holds = |kind: &str| {
        conditions
            .iter()
            .any(|c| c.type_ == kind && c.status == "True")
    };
    if holds("Complete") {
        Some(true)
    } else if holds("Failed") {
        Some(false)
    } else {
        None
    }
}

/// The outcome in the termination message of the Job's Pod.
async fn outcome(cluster: &KubeCluster, job: &str) -> Result<Outcome, RunError> {
    let pods: Api<Pod> = Api::namespaced(cluster.client().clone(), NAMESPACE);
    let list = pods
        .list(&ListParams::default().labels(&format!("job-name={job}")))
        .await
        .map_err(|e| RunError::Progress(format!("listing the Pods of Job {job}: {e}")))?;
    let message = list
        .items
        .iter()
        .filter_map(|p| p.status.as_ref()?.container_statuses.as_ref())
        .flatten()
        .find_map(|s| s.state.as_ref()?.terminated.as_ref()?.message.clone())
        .ok_or_else(|| {
            RunError::Progress(format!("Job {job} failed without a termination message"))
        })?;
    serde_json::from_str(&message)
        .map_err(|e| RunError::Progress(format!("Job {job}: {e}: {message}")))
}

/// The namespace, ServiceAccount and binding that Zeabur's chart gives the Jobs.
async fn access(cluster: &KubeCluster) -> Result<(), RunError> {
    let client = cluster.client().clone();
    let params = PatchParams::apply(FIELD_MANAGER).force();
    let apply_error =
        |what: &'static str| move |e: kube::Error| RunError::Progress(format!("{what}: {e}"));
    let namespace = Namespace {
        metadata: ObjectMeta {
            name: Some(NAMESPACE.to_owned()),
            labels: Some(BTreeMap::from([(
                "pod-security.kubernetes.io/enforce".to_owned(),
                "restricted".to_owned(),
            )])),
            ..ObjectMeta::default()
        },
        ..Namespace::default()
    };
    Api::<Namespace>::all(client.clone())
        .patch(NAMESPACE, &params, &Patch::Apply(&namespace))
        .await
        .map_err(apply_error("the Job namespace"))?;
    let account = ServiceAccount {
        metadata: ObjectMeta {
            name: Some(SERVICE_ACCOUNT.to_owned()),
            namespace: Some(NAMESPACE.to_owned()),
            ..ObjectMeta::default()
        },
        automount_service_account_token: Some(false),
        ..ServiceAccount::default()
    };
    Api::<ServiceAccount>::namespaced(client.clone(), NAMESPACE)
        .patch(SERVICE_ACCOUNT, &params, &Patch::Apply(&account))
        .await
        .map_err(apply_error("the Job ServiceAccount"))?;
    let binding = ClusterRoleBinding {
        metadata: ObjectMeta {
            name: Some(SERVICE_ACCOUNT.to_owned()),
            ..ObjectMeta::default()
        },
        role_ref: RoleRef {
            api_group: "rbac.authorization.k8s.io".to_owned(),
            kind: "ClusterRole".to_owned(),
            name: "cluster-admin".to_owned(),
        },
        subjects: Some(vec![Subject {
            kind: "ServiceAccount".to_owned(),
            name: SERVICE_ACCOUNT.to_owned(),
            namespace: Some(NAMESPACE.to_owned()),
            ..Subject::default()
        }]),
    };
    Api::<ClusterRoleBinding>::all(client)
        .patch(SERVICE_ACCOUNT, &params, &Patch::Apply(&binding))
        .await
        .map_err(apply_error("the Job ClusterRoleBinding"))?;
    Ok(())
}
