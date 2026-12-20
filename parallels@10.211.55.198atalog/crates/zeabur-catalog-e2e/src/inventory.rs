//! Account for objects created during one cluster test.

use std::collections::BTreeSet;

use futures_util::{TryStreamExt as _, stream};
use k8s_openapi::api::core::v1::{PersistentVolume, PersistentVolumeClaim};
use kube::api::ListParams;
use kube::runtime::wait::{await_condition, conditions};
use kube::{Api, ResourceExt as _};
use tokio::time::timeout_at;
use zeabur_catalog_engine::cluster::Cluster as _;
use zeabur_catalog_engine::plan::Place;
use zeabur_catalog_kube::KubeCluster;

use crate::Result;
use crate::checks::{deadline, delete, resource};

/// Resources that churn or are owned by another tracked object.
const IGNORED: &[&str] = &[
    "events",
    "events.events.k8s.io",
    "leases.coordination.k8s.io",
    "endpoints",
    "endpointslices.discovery.k8s.io",
    "pods",
    "replicasets.apps",
    "controllerrevisions.apps",
    "jobs.batch",
    "componentstatuses",
    "certificatesigningrequests.certificates.k8s.io",
    "nodes.metrics.k8s.io",
    "pods.metrics.k8s.io",
    "selfsubjectreviews.authentication.k8s.io",
    "etcdsnapshotfiles.k3s.cattle.io",
];

/// An object's identity, independent of API version.
#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct Object {
    /// The plural resource name and API group, when present.
    resource: String,
    /// The namespace, if any.
    namespace: String,
    /// The resource name.
    name: String,
}

/// Lists metadata of every listable resource.
pub(crate) async fn read(cluster: &KubeCluster) -> Result<BTreeSet<Object>> {
    let served = cluster.served_resources().await?;
    stream::iter(
        served
            .iter()
            .filter(|r| r.verbs.iter().any(|verb| verb == "list"))
            .filter_map(|r| {
                let name = qualified(&r.resource, &r.group);
                (!IGNORED.contains(&name.as_str())).then_some((r, name))
            })
            .map(|(r, name)| {
                let api = cluster.api(&resource(r), None);
                Ok(async move {
                    let list = match api.list_metadata(&ListParams::default()).await {
                        Ok(list) => list,
                        Err(kube::Error::Api(status))
                            if status.code == 404 || status.code == 410 =>
                        {
                            return Ok(Vec::new());
                        }
                        Err(error) => return Err(format!("listing {name}: {error}").into()),
                    };
                    Ok(list
                        .items
                        .into_iter()
                        .map(|item| Object {
                            resource: name.clone(),
                            namespace: item.namespace().unwrap_or_default(),
                            name: item.name_any(),
                        })
                        .collect())
                })
            }),
    )
    .try_buffer_unordered(8)
    .try_fold(BTreeSet::new(), |mut inventory, objects| async {
        inventory.extend(objects);
        Ok(inventory)
    })
    .await
}

/// Checks all new objects against the leftovers in the removal plans.
pub(crate) async fn check(
    cluster: &KubeCluster,
    before: &BTreeSet<Object>,
    allowed: &BTreeSet<String>,
) -> Result {
    let after = read(cluster).await?;
    let added: Vec<_> = after.difference(before).collect();
    let groups: BTreeSet<_> = added
        .iter()
        .filter(|object| {
            object.resource == "customresourcedefinitions.apiextensions.k8s.io"
                && declared(object, allowed)
        })
        .filter_map(|object| object.name.split_once('.').map(|(_, group)| group))
        .collect();
    let volumes = Api::<PersistentVolume>::all(cluster.client().clone());
    let mut residue = Vec::new();
    for object in added {
        if object.resource == "persistentvolumes" {
            let Some(volume) = volumes.get_opt(&object.name).await? else {
                continue;
            };
            let spec = volume.spec.as_ref();
            if wait_for_volume(cluster, &volumes, &volume).await? {
                continue;
            }
            if let Some(claim) = spec.and_then(|s| s.claim_ref.as_ref())
                && let (Some(namespace), Some(name)) = (&claim.namespace, &claim.name)
                && declared(
                    &Object {
                        resource: "persistentvolumeclaims".to_owned(),
                        namespace: namespace.clone(),
                        name: name.clone(),
                    },
                    allowed,
                )
            {
                continue;
            }
        }
        let group = object.resource.split_once('.').map(|(_, group)| group);
        let api_service_group = (object.resource == "apiservices.apiregistration.k8s.io")
            .then(|| object.name.split_once('.').map(|(_, group)| group))
            .flatten();
        if !declared(object, allowed)
            && !revision_of_earlier_release(object, before)
            && !group
                .into_iter()
                .chain(api_service_group)
                .any(|group| groups.contains(group))
        {
            residue.push(format!(
                "{} {}/{}",
                object.resource, object.namespace, object.name
            ));
        }
    }
    if !residue.is_empty() {
        return Err(format!(
            "unexpected cluster objects after removal:\n{}",
            residue.join("\n")
        )
        .into());
    }
    Ok(())
}

/// A new revision of a Helm release that was there before the test, such as an add-on the
/// distribution packages: Helm keeps one Secret per revision.
fn revision_of_earlier_release(object: &Object, before: &BTreeSet<Object>) -> bool {
    let release = |o: &Object| {
        (o.resource == "secrets")
            .then(|| o.name.strip_prefix("sh.helm.release.v1."))
            .flatten()
            .and_then(|rest| rest.rsplit_once(".v"))
            .map(|(release, _)| (o.namespace.clone(), release.to_owned()))
    };
    release(object).is_some_and(|r| before.iter().any(|b| release(b).as_ref() == Some(&r)))
}

/// Waits for test volumes whose claims are gone while their drivers can still remove them.
pub(crate) async fn settle_volumes(cluster: &KubeCluster, before: &BTreeSet<Object>) -> Result {
    let api = Api::<PersistentVolume>::all(cluster.client().clone());
    for volume in api.list(&ListParams::default()).await?.items {
        let object = Object {
            resource: "persistentvolumes".to_owned(),
            namespace: String::new(),
            name: volume.name_any(),
        };
        if !before.contains(&object) {
            wait_for_volume(cluster, &api, &volume).await?;
        }
    }
    Ok(())
}

/// Watches a Delete-policy volume after it is released or its claim disappears.
async fn wait_for_volume(
    cluster: &KubeCluster,
    api: &Api<PersistentVolume>,
    volume: &PersistentVolume,
) -> Result<bool> {
    let Some(spec) = volume.spec.as_ref() else {
        return Ok(false);
    };
    if spec.persistent_volume_reclaim_policy.as_deref() != Some("Delete") {
        return Ok(false);
    }
    let released = volume
        .status
        .as_ref()
        .is_some_and(|status| status.phase.as_deref() == Some("Released"));
    if !released {
        let Some((namespace, name)) = spec
            .claim_ref
            .as_ref()
            .and_then(|claim| Some((claim.namespace.as_deref()?, claim.name.as_deref()?)))
        else {
            return Ok(false);
        };
        let claims = Api::<PersistentVolumeClaim>::namespaced(cluster.client().clone(), namespace);
        if claims.get_opt(name).await?.is_some() {
            return Ok(false);
        }
    }
    let name = volume.name_any();
    let uid = volume.uid().ok_or("PersistentVolume has no UID")?;
    timeout_at(
        deadline(120),
        await_condition(api.clone(), &name, conditions::is_deleted(&uid)),
    )
    .await
    .map_err(|error| format!("volume {name} was released but not deleted: {error}"))??;
    Ok(true)
}

/// Deletes what the test left behind, so the next test starts from the cluster it found.
pub(crate) async fn clear(cluster: &KubeCluster, before: &BTreeSet<Object>) -> Result {
    let added: Vec<_> = read(cluster).await?.difference(before).cloned().collect();
    let namespaces: BTreeSet<_> = added
        .iter()
        .filter(|object| object.resource == "namespaces")
        .map(|object| object.name.as_str())
        .collect();
    let served = cluster.served_resources().await?;
    // Objects in a deleted namespace go with it.
    for object in added
        .iter()
        .filter(|object| !namespaces.contains(object.namespace.as_str()))
    {
        let Some(served) = served
            .iter()
            .find(|r| qualified(&r.resource, &r.group) == object.resource)
        else {
            continue;
        };
        let place = Place {
            resource: resource(served),
            namespace: (!object.namespace.is_empty()).then(|| object.namespace.clone()),
            name: object.name.clone(),
        };
        let api = cluster.api(&place.resource, place.namespace.as_deref());
        let Some(found) = api.get_metadata_opt(&place.name).await? else {
            continue;
        };
        let uid = found.uid().ok_or("listed object has no UID")?;
        delete(cluster, &place, &uid).await.map_err(|error| {
            format!(
                "deleting leftover {} {}: {error}",
                object.resource, object.name
            )
        })?;
    }
    Ok(())
}

/// A resource name qualified by its API group, as the inventory names it.
fn qualified(resource: &str, group: &str) -> String {
    if group.is_empty() {
        resource.to_owned()
    } else {
        format!("{resource}.{group}")
    }
}

/// Interprets resource names, named leftovers, retained input Secrets and leftover namespaces.
/// A kept namespace keeps what is in it, as a kept CRD keeps its objects.
fn declared(object: &Object, allowed: &BTreeSet<String>) -> bool {
    let short = object
        .resource
        .split_once('.')
        .map_or(object.resource.as_str(), |(short, _)| short);
    allowed.contains(short)
        || allowed.contains(&format!("{short}/{}", object.name))
        || short == "secrets" && allowed.contains(&format!("{}/{}", object.namespace, object.name))
        || !object.namespace.is_empty()
            && allowed.contains(&format!("namespaces/{}", object.namespace))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_object(namespace: &str, name: &str) -> Object {
        Object {
            resource: "secrets".to_owned(),
            namespace: namespace.to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn only_new_revisions_of_a_release_from_before_the_test_are_history() {
        let before = BTreeSet::from([release_object(
            "kube-system",
            "sh.helm.release.v1.traefik.v1",
        )]);
        assert!(revision_of_earlier_release(
            &release_object("kube-system", "sh.helm.release.v1.traefik.v2"),
            &before
        ));
        for leftover in [
            release_object("kube-system", "sh.helm.release.v1.crowdsec.v1"),
            release_object("default", "sh.helm.release.v1.traefik.v2"),
            release_object("kube-system", "traefik"),
        ] {
            assert!(!revision_of_earlier_release(&leftover, &before));
        }
    }
}
