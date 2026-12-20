//! Kubernetes operations shared by subject checks.

mod requests;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use futures_util::{StreamExt as _, TryStreamExt as _};
use k8s_openapi::api::core::v1::{Namespace, PersistentVolumeClaim};
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::api::{ApiResource, DeleteParams, DynamicObject, PostParams, Preconditions};
use kube::runtime::{WatchStreamExt as _, wait, watcher};
use kube::{Api, ResourceExt as _};
pub(crate) use requests::Http;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::time::{Instant, timeout_at};
use zeabur_catalog_engine::cluster::Cluster as _;
use zeabur_catalog_engine::inputs::Values;
use zeabur_catalog_engine::objects::{FIELD_MANAGER, ServedResource};
use zeabur_catalog_engine::plan::Place;
use zeabur_catalog_engine::snapshot::Snapshot;
use zeabur_catalog_engine::steps::{Download, dynamic};
use zeabur_catalog_kube::{KubeCluster, Run, install, manifest, ready, remove, until};

use crate::{Result, S3, components};

/// Namespace for component check objects.
pub(crate) const SMOKE: &str = "catalog-smoke";

/// A named write to delete by UID during cleanup.
type Written = (Place, String);

/// Inputs and writes of one cluster test.
#[derive(Debug)]
pub(crate) struct Context<'a> {
    /// The disposable cluster.
    pub(crate) cluster: &'a KubeCluster,
    /// Catalog data from the static API.
    snapshot: &'a Snapshot,
    /// Manifest cache shared with the CLI.
    cache: &'a Path,
    /// The namespace of the current check.
    pub(crate) namespace: String,
    /// The S3 store when the subject needs one.
    pub(crate) store: S3,
    /// Objects to remove before their namespaces and controllers.
    objects: Vec<Written>,
    /// Namespaces owned by this test.
    namespaces: Vec<Written>,
}

impl<'a> Context<'a> {
    /// Starts with placeholder values and no recorded writes.
    pub(crate) fn new(cluster: &'a KubeCluster, snapshot: &'a Snapshot, cache: &'a Path) -> Self {
        Self {
            cluster,
            snapshot,
            cache,
            namespace: SMOKE.to_owned(),
            store: S3::placeholder(),
            objects: Vec::new(),
            namespaces: Vec::new(),
        }
    }

    /// Creates a test namespace with a Pod Security profile.
    pub(crate) async fn create_namespace(&mut self, name: &str, level: &str) -> Result {
        let namespace = Namespace {
            metadata: ObjectMeta {
                name: Some(name.to_owned()),
                labels: Some(BTreeMap::from([(
                    "pod-security.kubernetes.io/enforce".to_owned(),
                    level.to_owned(),
                )])),
                ..ObjectMeta::default()
            },
            ..Namespace::default()
        };
        let api = Api::<Namespace>::all(self.cluster.client().clone());
        let params = PostParams {
            field_manager: Some(FIELD_MANAGER.to_owned()),
            ..PostParams::default()
        };
        let created = api.create(&params, &namespace).await?;
        self.namespaces.push((
            Place {
                resource: ApiResource::erase::<Namespace>(&()),
                namespace: None,
                name: name.to_owned(),
            },
            created.uid().ok_or("namespace has no UID")?,
        ));
        Ok(())
    }

    /// Applies an object with its authoritative Kubernetes type.
    pub(crate) async fn apply<K>(&mut self, yaml: &str) -> Result
    where
        K: k8s_openapi::Resource + Serialize + DeserializeOwned,
    {
        self.apply_object(object::<K>(yaml)?).await
    }

    /// Applies a custom resource.
    pub(crate) async fn apply_custom(&mut self, yaml: &str) -> Result {
        self.apply_object(serde_saphyr::from_str(yaml)?).await
    }

    /// Applies a fixture object and records it for foreground deletion.
    pub(crate) async fn apply_object(&mut self, mut object: DynamicObject) -> Result {
        let types = object.types.as_ref().ok_or("test object has no type")?;
        let version = types.api_version.parse::<kube::core::GroupVersion>()?;
        let kind = format!("{}.{}", types.kind, version.group);
        let mut place = self
            .place(&kind, object.namespace().as_deref(), &object.name_any())
            .await?;
        place.resource.version = version.version;
        place.resource.api_version.clone_from(&types.api_version);
        if let Some(ns) = &place.namespace {
            object.metadata.namespace = Some(ns.clone());
        }
        let written = self
            .cluster
            .apply(&place.resource, &object, false, false)
            .await?;
        let uid = written.uid.ok_or("test object has no UID")?;
        // A check may apply the same object again to verify a rollout.
        if !self
            .objects
            .iter()
            .any(|(known, id)| *known == place && *id == uid)
        {
            self.objects.push((place, uid));
        }
        Ok(())
    }

    /// Removes the component and installs it again with its test settings, in the same cluster.
    pub(crate) async fn reinstall(&self, id: &str) -> Result {
        let fetch = |download: &Download| manifest(self.cache, false, &download.url);
        let given = Values::from([(id.to_owned(), components::test(id, &self.store).settings)]);
        let install_run = Run {
            snapshot: self.snapshot,
            given: &given,
            manifests: &fetch,
            deadline: deadline(900),
            health: true,
            // An e2e run does not wait for Let's Encrypt.
            acme_registration: false,
            on_step: None,
        };
        let removal = Run {
            given: &Values::new(),
            deadline: deadline(600),
            ..install_run
        };
        remove(self.cluster, &removal, id)
            .await
            .map_err(|error| format!("removing {id}: {error}"))?;
        install(self.cluster, &install_run, id)
            .await
            .map_err(|error| format!("installing {id} again: {error}"))?;
        Ok(())
    }

    /// The `metadata.uid` of an object named as `kind/name`.
    pub(crate) async fn uid(&self, namespace: Option<&str>, object: &str) -> Result<String> {
        let (kind, name) = object.split_once('/').ok_or("expected kind/name")?;
        let place = self.place(kind, namespace, name).await?;
        let api = self
            .cluster
            .api(&place.resource, place.namespace.as_deref());
        Ok(api.get(name).await?.uid().ok_or("object has no UID")?)
    }

    /// Waits for the engine's readiness for an object named as `kind/name`.
    pub(crate) async fn ready(
        &self,
        namespace: Option<&str>,
        object: &str,
        seconds: u64,
    ) -> Result {
        let (kind, name) = object.split_once('/').ok_or("expected kind/name")?;
        let place = self.place(kind, namespace, name).await?;
        ready(
            self.cluster,
            &place.resource,
            place.namespace.as_deref(),
            name,
            deadline(seconds),
        )
        .await?;
        Ok(())
    }

    /// Waits for a specific assertion on an object.
    pub(crate) async fn until(
        &self,
        namespace: Option<&str>,
        object: &str,
        seconds: u64,
        assertion: impl Fn(&DynamicObject) -> bool + Send + Sync,
    ) -> Result {
        let (kind, name) = object.split_once('/').ok_or("expected kind/name")?;
        let place = self.place(kind, namespace, name).await?;
        until(
            self.cluster,
            &place.resource,
            place.namespace.as_deref(),
            name,
            deadline(seconds),
            assertion,
        )
        .await?;
        Ok(())
    }

    /// Waits for every object in the selected collection to pass its assertion.
    pub(crate) async fn all(
        &self,
        namespace: Option<&str>,
        kind: &str,
        selector: &str,
        seconds: u64,
        assertion: impl Fn(&DynamicObject) -> bool + Send + Sync,
    ) -> Result {
        let place = self.place(kind, namespace, "").await?;
        let api = self
            .cluster
            .api(&place.resource, place.namespace.as_deref());
        let mut watch = watcher(api, watcher::Config::default().labels(selector))
            .default_backoff()
            .boxed();
        let done = timeout_at(deadline(seconds), async {
            let mut objects = BTreeMap::new();
            let mut initialized = false;
            while let Some(event) = watch.try_next().await? {
                match event {
                    watcher::Event::Init => {
                        initialized = false;
                        objects.clear();
                    }
                    watcher::Event::InitDone => initialized = true,
                    watcher::Event::InitApply(object) | watcher::Event::Apply(object) => {
                        objects.insert(object.name_any(), assertion(&object));
                    }
                    watcher::Event::Delete(object) => {
                        objects.remove(&object.name_any());
                    }
                }
                if initialized && !objects.is_empty() && objects.values().all(|ready| *ready) {
                    return Ok(true);
                }
            }
            Ok::<_, watcher::Error>(false)
        })
        .await
        .map_err(|error| format!("waiting for {kind} ({selector}): {error}"))??;
        if !done {
            return Err(format!("watch ended before {kind} ({selector}) was ready").into());
        }
        Ok(())
    }

    /// Deletes fixture objects and namespaces before removing their controllers.
    pub(crate) async fn cleanup(&mut self, errors: &mut Vec<String>) {
        for (place, uid) in self
            .objects
            .drain(..)
            .rev()
            .chain(self.namespaces.drain(..).rev())
        {
            if let Err(error) = delete(self.cluster, &place, &uid).await {
                errors.push(format!(
                    "deleting {}/{}: {error}",
                    place.resource.kind, place.name
                ));
            }
        }
    }

    /// Resolves a kind or plural and its optional exact group.
    async fn place(&self, kind: &str, namespace: Option<&str>, name: &str) -> Result<Place> {
        let (kind, group) = kind
            .split_once('.')
            .map_or((kind, None), |(kind, group)| (kind, Some(group)));
        let find = |served: Vec<ServedResource>| {
            served.into_iter().find(|r| {
                (r.kind.eq_ignore_ascii_case(kind) || r.resource == kind)
                    && group.is_none_or(|group| r.group == group)
            })
        };
        let mut served = find(self.cluster.served_resources().await?);
        if served.is_none()
            && let Some(group) = group
        {
            // A CRD the install just wrote is served once it is Established.
            let crds = Api::<CustomResourceDefinition>::all(self.cluster.client().clone());
            timeout_at(
                deadline(180),
                wait::await_condition(
                    crds,
                    &format!("{kind}.{group}"),
                    wait::conditions::is_crd_established(),
                ),
            )
            .await
            .map_err(|_elapsed| format!("CRD {kind}.{group} was not established"))??;
            served = find(self.cluster.served_resources().await?);
        }
        let served =
            served.ok_or_else(|| format!("the cluster does not serve {kind} ({group:?})"))?;
        Ok(Place {
            resource: resource(&served),
            namespace: served
                .namespaced
                .then(|| namespace.unwrap_or(&self.namespace).to_owned()),
            name: name.to_owned(),
        })
    }
}

/// Converts discovery into the resource used in request URLs.
pub(crate) fn resource(served: &ServedResource) -> ApiResource {
    ApiResource {
        group: served.group.clone(),
        version: served.version.clone(),
        api_version: if served.group.is_empty() {
            served.version.clone()
        } else {
            format!("{}/{}", served.group, served.version)
        },
        kind: served.kind.clone(),
        plural: served.resource.clone(),
    }
}

/// A deadline in seconds from now.
pub(crate) fn deadline(seconds: u64) -> Instant {
    Instant::now() + Duration::from_secs(seconds)
}

/// Decodes a fixture with the Kubernetes type and converts it to a write.
pub(crate) fn object<K>(yaml: &str) -> Result<DynamicObject>
where
    K: k8s_openapi::Resource + Serialize + DeserializeOwned,
{
    Ok(dynamic(&serde_saphyr::from_str::<K>(yaml)?)?)
}

/// Decodes a watched object before calling its typed assertion.
pub(crate) fn typed<K: kube::Resource + DeserializeOwned>(
    object: &DynamicObject,
    predicate: impl FnOnce(K) -> bool,
) -> bool {
    object.clone().try_parse().is_ok_and(predicate)
}

/// Tests whether a PersistentVolumeClaim has been provisioned and bound.
pub(crate) fn bound(object: &DynamicObject) -> bool {
    typed::<PersistentVolumeClaim>(object, |claim| {
        claim.status.and_then(|status| status.phase).as_deref() == Some("Bound")
    })
}

/// Tests the value of one custom-resource field.
#[expect(
    clippy::disallowed_methods,
    reason = "assertions read one field of a custom resource"
)]
pub(crate) fn field(object: &DynamicObject, pointer: &str, expected: &str) -> bool {
    object
        .data
        .pointer(pointer)
        .and_then(|value| value.as_str())
        == Some(expected)
}

/// Tests whether a custom resource reported the condition.
#[expect(
    clippy::disallowed_methods,
    reason = "the rest of the custom resource is opaque"
)]
pub(crate) fn condition(object: &DynamicObject, kind: &str) -> bool {
    // Some operators omit lastTransitionTime or observedGeneration.
    #[derive(Deserialize)]
    struct Condition {
        /// Condition type.
        #[serde(rename = "type")]
        kind: String,
        /// Condition status.
        status: String,
    }
    #[derive(Deserialize)]
    struct Status {
        /// Reported conditions.
        conditions: Vec<Condition>,
    }
    object.data.get("status").is_some_and(|status| {
        serde_json::from_value::<Status>(status.clone()).is_ok_and(|status| {
            status
                .conditions
                .iter()
                .any(|c| c.kind == kind && c.status == "True")
        })
    })
}

/// Deletes an object in the foreground and waits for its UID to disappear.
pub(crate) async fn delete(cluster: &KubeCluster, place: &Place, uid: &str) -> Result {
    let api = cluster.api(&place.resource, place.namespace.as_deref());
    let params = DeleteParams {
        preconditions: Some(Preconditions {
            uid: Some(uid.to_owned()),
            resource_version: None,
        }),
        ..DeleteParams::foreground()
    };
    match api.delete(&place.name, &params).await {
        Ok(_) => {}
        Err(kube::Error::Api(status)) if status.code == 404 => return Ok(()),
        Err(error) => return Err(error.into()),
    }
    timeout_at(
        deadline(240),
        wait::await_condition(api, &place.name, wait::conditions::is_deleted(uid)),
    )
    .await??;
    Ok(())
}

/// Makes a comma-separated label selector.
fn labels(values: &BTreeMap<String, String>) -> String {
    values
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(",")
}
