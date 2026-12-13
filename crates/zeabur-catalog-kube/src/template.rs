//! Apply and remove rendered template objects.

use std::collections::BTreeMap;
use std::time::Duration;

use futures_util::{TryStreamExt as _, stream};
use k8s_openapi::api::core::v1::Namespace;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::Api;
use kube::runtime::wait::{await_condition, conditions};
use kube_core::params::{DeleteParams, PostParams, Preconditions};
use kube_core::{ApiResource, DynamicObject, GroupVersion};
use tokio::time::{Instant, timeout_at};
use zeabur_catalog_engine::cluster::{Cluster, ClusterError};
use zeabur_catalog_engine::objects::{FIELD_MANAGER, ServedResource};
use zeabur_catalog_engine::plan::Place;
use zeabur_catalog_engine::pod_security::Level;
use zeabur_catalog_engine::steps::dynamic;
use zeabur_catalog_engine::template::{self, Options};
use zeabur_catalog_format::common::PodSecurity;
use zeabur_catalog_format::template::Published;

use crate::cluster::client_error;
use crate::run::random;
use crate::{KubeCluster, RunError, ready};

/// The namespace and objects created by a template install.
#[derive(Debug)]
pub struct AppliedTemplate {
    namespace: String,
    uid: String,
    objects: Vec<(Place, String)>,
}

/// Creates a namespace and applies setup objects, generated Secrets and rendered objects.
///
/// # Errors
///
/// The template cannot render, it names an API the cluster does not serve, a write fails, or
/// the deadline passes. A failed install attempts to remove the objects it created.
pub async fn apply_template(
    cluster: &KubeCluster,
    id: &str,
    published: &Published,
    manifests: &str,
    options: Options<'_>,
    setup: &[DynamicObject],
    deadline: Instant,
) -> Result<AppliedTemplate, RunError> {
    let mut applied = None;
    apply_in_namespace(
        cluster,
        id,
        published,
        manifests,
        options,
        setup,
        deadline,
        &mut applied,
    )
    .await?;
    applied.ok_or_else(|| RunError::Template("template namespace was not recorded".to_owned()))
}

/// Creates and records a namespace before installing a dependency with namespaced RBAC.
///
/// # Errors
/// Fails if the name is taken or Kubernetes does not return a UID.
pub async fn create_template_namespace(
    cluster: &KubeCluster,
    id: &str,
    published: &Published,
    name: &str,
) -> Result<AppliedTemplate, RunError> {
    let api = Api::<Namespace>::all(cluster.client().clone());
    let ns = namespace(id, published, name);
    let params = PostParams {
        field_manager: Some(FIELD_MANAGER.to_owned()),
        ..PostParams::default()
    };
    let created = api.create(&params, &ns).await.map_err(client_error)?;
    let uid = created.metadata.uid.ok_or_else(|| missing_uid(name))?;
    Ok(AppliedTemplate {
        namespace: name.to_owned(),
        uid,
        objects: Vec::new(),
    })
}

/// Like [`apply_template`], optionally using a namespace created for this installation.
///
/// # Errors
/// Returns the same errors as [`apply_template`].
#[expect(
    clippy::too_many_arguments,
    reason = "the caller records the namespace before installing dependencies"
)]
pub async fn apply_in_namespace(
    cluster: &KubeCluster,
    id: &str,
    published: &Published,
    manifests: &str,
    options: Options<'_>,
    setup: &[DynamicObject],
    deadline: Instant,
    applied: &mut Option<AppliedTemplate>,
) -> Result<(), RunError> {
    let work = async {
        let rendered = template::render(id, published, manifests, &options)?;
        let secrets = template::generated_secrets(id, published, manifests, &options, &mut random)?;
        let served = cluster.served_resources().await?;
        let objects = setup
            .iter()
            .cloned()
            .map(Ok)
            .chain(secrets.iter().map(dynamic))
            .chain(
                rendered
                    .into_iter()
                    .map(|object| serde_json::from_value(object).map_err(|e| e.to_string())),
            )
            .map(|object| {
                let mut object = object.map_err(RunError::Template)?;
                let place = place(&mut object, &served, options.namespace)?;
                Ok::<_, RunError>((place, object))
            })
            .collect::<Result<Vec<_>, _>>()?;

        if let Some(prepared) = applied.as_ref() {
            let api = Api::<Namespace>::all(cluster.client().clone());
            let live = api
                .get_metadata(options.namespace)
                .await
                .map_err(client_error)?;
            if prepared.namespace != options.namespace
                || live.metadata.uid.as_ref() != Some(&prepared.uid)
            {
                return Err(RunError::Template("template namespace changed".into()));
            }
        } else {
            *applied =
                Some(create_template_namespace(cluster, id, published, options.namespace).await?);
        }
        let written = applied
            .as_mut()
            .ok_or_else(|| missing_uid(options.namespace))?;
        for (place, object) in objects {
            let object = cluster
                .apply(&place.resource, &object, false, false)
                .await?;
            let uid = object.uid.ok_or_else(|| missing_uid(&place.name))?;
            written.objects.push((place, uid));
        }
        Ok(())
    };
    let result = timeout_at(deadline, work).await.unwrap_or_else(|_| {
        Err(RunError::Deadline(format!(
            "applying template {id} to {}",
            options.namespace
        )))
    });
    if let Err(error) = result {
        if let Some(applied) = applied.take()
            && let Err(cleanup) =
                delete_template(cluster, &applied, Instant::now() + Duration::from_mins(4)).await
        {
            return Err(RunError::Template(format!("{error}; cleanup: {cleanup}")));
        }
        return Err(error);
    }
    Ok(())
}

/// Waits for each object applied for the template to become current.
///
/// # Errors
///
/// An object fails to become current before the deadline or a watch fails.
pub async fn wait_template(
    cluster: &KubeCluster,
    applied: &AppliedTemplate,
    deadline: Instant,
) -> Result<(), RunError> {
    stream::iter(applied.objects.iter().map(|(place, _)| {
        Ok(ready(
            cluster,
            &place.resource,
            place.namespace.as_deref(),
            &place.name,
            deadline,
        ))
    }))
    .try_buffer_unordered(16)
    .try_for_each(|_| async { Ok(()) })
    .await
}

/// Deletes the objects in the foreground, then waits for the namespace to disappear.
///
/// # Errors
///
/// A delete or watch fails, or the namespace remains at the deadline.
pub async fn delete_template(
    cluster: &KubeCluster,
    applied: &AppliedTemplate,
    deadline: Instant,
) -> Result<(), RunError> {
    let mut first_error = None;
    for (place, uid) in applied.objects.iter().rev() {
        if let Err(error) = delete_and_wait(
            cluster,
            &place.resource,
            place.namespace.as_deref(),
            &place.name,
            uid,
            deadline,
        )
        .await
        {
            first_error.get_or_insert(error);
        }
    }
    let namespace = delete_and_wait(
        cluster,
        &ApiResource::erase::<Namespace>(&()),
        None,
        &applied.namespace,
        &applied.uid,
        deadline.max(Instant::now() + Duration::from_secs(30)),
    )
    .await;
    first_error.map_or(namespace, Err)
}

async fn delete_and_wait(
    cluster: &KubeCluster,
    resource: &ApiResource,
    namespace: Option<&str>,
    name: &str,
    uid: &str,
    deadline: Instant,
) -> Result<(), RunError> {
    let api = cluster.api(resource, namespace);
    let what = format!("{}/{name}", api.resource_url());
    let work = async {
        let params = DeleteParams {
            preconditions: Some(Preconditions {
                uid: Some(uid.to_owned()),
                resource_version: None,
            }),
            ..DeleteParams::foreground()
        };
        match cluster
            .delete_with(resource, namespace, name, &params)
            .await
        {
            Ok(_) => {}
            Err(error) if error.is_not_found() => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        await_condition(api, name, conditions::is_deleted(uid))
            .await
            .map_err(|error| RunError::Watch {
                what: what.clone(),
                error: error.to_string(),
            })?;
        Ok(())
    };
    timeout_at(deadline, work)
        .await
        .map_err(|_elapsed| RunError::Deadline(format!("deleting {what}")))?
}

fn namespace(id: &str, published: &Published, name: &str) -> Namespace {
    let enforce = if published
        .services
        .iter()
        .any(|service| service.pod_security == PodSecurity::Baseline)
    {
        Level::Baseline
    } else {
        Level::Restricted
    };
    let mut labels = template::labels(id, &published.template, &BTreeMap::new());
    labels.extend(
        [
            (Level::ENFORCE, enforce),
            (Level::AUDIT, Level::Restricted),
            (Level::WARN, enforce),
        ]
        .map(|(key, level)| (key.to_owned(), level.as_str().to_owned())),
    );
    Namespace {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            labels: Some(labels),
            ..ObjectMeta::default()
        },
        ..Namespace::default()
    }
}

fn place(
    object: &mut DynamicObject,
    served: &[ServedResource],
    namespace: &str,
) -> Result<Place, RunError> {
    let types = object
        .types
        .as_ref()
        .ok_or_else(|| RunError::Template("template object has no type".to_owned()))?;
    let gv = types
        .api_version
        .parse::<GroupVersion>()
        .map_err(|e| RunError::Template(e.to_string()))?;
    let resource = served
        .iter()
        .find(|r| r.group == gv.group && r.kind == types.kind)
        .ok_or_else(|| {
            RunError::Template(format!(
                "the cluster does not serve {} {}",
                types.api_version, types.kind
            ))
        })?;
    let name = object
        .metadata
        .name
        .clone()
        .ok_or_else(|| RunError::Template(format!("{} has no metadata.name", types.kind)))?;
    if resource.namespaced {
        if object
            .metadata
            .namespace
            .as_deref()
            .is_some_and(|ns| ns != namespace)
        {
            return Err(RunError::Template(format!(
                "{} {name} is outside namespace {namespace}",
                types.kind
            )));
        }
        object.metadata.namespace = Some(namespace.to_owned());
    } else {
        object.metadata.namespace = None;
    }
    Ok(Place {
        resource: ApiResource {
            group: gv.group,
            version: gv.version,
            api_version: types.api_version.clone(),
            kind: types.kind.clone(),
            plural: resource.resource.clone(),
        },
        namespace: object.metadata.namespace.clone(),
        name,
    })
}

fn missing_uid(name: &str) -> ClusterError {
    ClusterError::Decode(format!("{name} has no UID in the write response"))
}
