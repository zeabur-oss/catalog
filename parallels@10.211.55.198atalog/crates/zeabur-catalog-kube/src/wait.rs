//! Waits on one Kubernetes object.

use k8s_openapi::jiff::Timestamp;
use kube::runtime::wait::await_condition;
use kube_core::{ApiResource, DynamicObject};
use tokio::time::{Instant, timeout_at};
use zeabur_catalog_engine::progress::{Progress, object_progress};

use crate::{KubeCluster, RunError};

/// Waits until the engine's kstatus readiness marks the object current.
///
/// # Errors
///
/// The watch fails, or the object does not become current by the deadline.
pub async fn ready(
    cluster: &KubeCluster,
    resource: &ApiResource,
    namespace: Option<&str>,
    name: &str,
    deadline: Instant,
) -> Result<DynamicObject, RunError> {
    until(cluster, resource, namespace, name, deadline, |object| {
        object_progress(
            &resource.group,
            &resource.kind,
            Some(object),
            Timestamp::now(),
        ) == Progress::Ready
    })
    .await
}

/// Waits until a named object exists and passes `condition`.
///
/// # Errors
///
/// The watch fails, or no object passes the condition by the deadline.
pub async fn until(
    cluster: &KubeCluster,
    resource: &ApiResource,
    namespace: Option<&str>,
    name: &str,
    deadline: Instant,
    condition: impl Fn(&DynamicObject) -> bool + Send + Sync,
) -> Result<DynamicObject, RunError> {
    let api = cluster.api(resource, namespace);
    let what = format!("{}/{name}", api.resource_url());
    let wait = await_condition(api.clone(), name, move |object: Option<&DynamicObject>| {
        object.is_some_and(&condition)
    });
    let Ok(result) = timeout_at(deadline, wait).await else {
        // The last state says why the wait failed.
        let last = match api.get_opt(name).await {
            Ok(Some(object)) => object.data.to_string(),
            Ok(None) => "not found".to_owned(),
            Err(error) => error.to_string(),
        };
        return Err(RunError::Deadline(format!(
            "waiting for {what}; last seen: {last}"
        )));
    };
    result
        .map_err(|e| RunError::Watch {
            what: what.clone(),
            error: e.to_string(),
        })?
        .ok_or_else(|| RunError::Watch {
            what,
            error: "object disappeared".to_owned(),
        })
}
