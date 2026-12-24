//! A [`Cluster`] in memory for the engine's tests. Its futures are ready at once, so [`ready`]
//! runs them without an executor.
//!
//! It is not kube-apiserver: an apply replaces the whole object, and it neither merges fields
//! nor tracks their managers. Its garbage collector runs only in
//! [`FakeCluster::collect_garbage`]. A test sets what only kube-apiserver decides (a refusal, an
//! apply that admission or a field conflict fails) with [`FakeCluster::refuse`] and
//! [`FakeCluster::fail_apply`].

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::pin;
use std::sync::{Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use k8s_openapi::api::core::v1::{Namespace, Secret};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference, Time};
use k8s_openapi::jiff::Timestamp;
use kube_core::params::{DeleteParams, PropagationPolicy};
use kube_core::{ApiResource, DynamicObject, Status};

use super::{Cluster, ClusterError, Written};
use crate::objects::{FIELD_MANAGER, SETTINGS_FIELD_MANAGER, ServedResource};

/// The output of `future`, which must be ready at once, as every call of [`FakeCluster`] is.
pub(crate) fn ready<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("a future of the fake cluster waited"),
    }
}

/// Where an object is: its resource's group and plural, its namespace (empty when it is
/// cluster-scoped) and its name.
type Key = (String, String, String, String);

fn key(resource: &ApiResource, namespace: Option<&str>, name: &str) -> Key {
    (
        resource.group.clone(),
        resource.plural.clone(),
        namespace.unwrap_or_default().to_owned(),
        name.to_owned(),
    )
}

/// How a write changed an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Apply,
    Delete,
}

/// One write the engine sent, refused or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Write {
    pub(crate) op: Op,
    pub(crate) kind: String,
    pub(crate) namespace: Option<String>,
    pub(crate) name: String,
    pub(crate) dry_run: bool,
    /// The field manager of an apply.
    pub(crate) field_manager: Option<&'static str>,
    /// The apply was forced.
    pub(crate) force: bool,
}

#[derive(Debug, Default)]
struct State {
    objects: BTreeMap<Key, DynamicObject>,
    /// `(group, plural)` of the resources that answer `403`.
    refused: BTreeSet<(String, String)>,
    /// `(group, plural)` of the resources whose API is gone and answers `404`.
    gone: BTreeSet<(String, String)>,
    failing: BTreeMap<Key, Status>,
    losing: BTreeSet<Key>,
    /// The `Warning` headers of each apply of an object.
    warning: BTreeMap<Key, Vec<String>>,
    writes: Vec<Write>,
    /// The last `resourceVersion` and `uid` given out.
    counter: u64,
}

/// A cluster in memory.
#[derive(Debug, Default)]
pub(crate) struct FakeCluster {
    pub(crate) version: String,
    pub(crate) served: Vec<ServedResource>,
    state: Mutex<State>,
}

fn status(code: u16, reason: &str, message: &str) -> ClusterError {
    Status::failure(message, reason).with_code(code).into()
}

fn not_found(resource: &ApiResource, name: &str) -> ClusterError {
    status(
        404,
        "NotFound",
        &format!("{} \"{name}\" not found", resource.plural),
    )
}

fn is_secret(resource: &ApiResource) -> bool {
    resource.group.is_empty() && resource.plural == "secrets"
}

/// `object` without a Secret's values.
fn hidden(resource: &ApiResource, object: &DynamicObject) -> DynamicObject {
    if !is_secret(resource) {
        return object.clone();
    }
    let mut secret: Secret = serde_json::to_value(object)
        .and_then(serde_json::from_value)
        .expect("a Secret");
    secret.data = None;
    secret.string_data = None;
    serde_json::to_value(secret)
        .and_then(serde_json::from_value)
        .expect("an object")
}

/// Whether `labels` match `selector`, of `key=value` terms separated by commas.
fn selects(selector: Option<&str>, labels: Option<&BTreeMap<String, String>>) -> bool {
    selector.into_iter().flat_map(|s| s.split(',')).all(|term| {
        let (key, value) = term
            .split_once('=')
            .expect("the fake cluster reads only key=value selectors");
        labels.and_then(|l| l.get(key)).map(String::as_str) == Some(value)
    })
}

impl FakeCluster {
    /// A cluster of kube-apiserver `version` that serves `served`.
    pub(crate) fn new(version: &str, served: Vec<ServedResource>) -> Self {
        Self {
            version: version.to_owned(),
            served,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("the fake cluster's lock")
    }

    /// Stores `object` as another client would write it, with a new `resourceVersion` and the
    /// `uid` of the object it replaces, and answers it as stored.
    pub(crate) fn put(&self, resource: &ApiResource, object: DynamicObject) -> DynamicObject {
        let mut state = self.state();
        state.store(resource, object)
    }

    /// The object as it is stored, a Secret with its values.
    pub(crate) fn object(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
    ) -> Option<DynamicObject> {
        self.state()
            .objects
            .get(&key(resource, namespace, name))
            .cloned()
    }

    /// Every read of `resource` answers `403 Forbidden`.
    pub(crate) fn refuse(&self, resource: &ApiResource) {
        self.state()
            .refused
            .insert((resource.group.clone(), resource.plural.clone()));
    }

    /// Every read of `resource` answers `404`, as kube-apiserver answers for a deleted CRD while
    /// discovery still lists it.
    pub(crate) fn drop_api(&self, resource: &ApiResource) {
        self.state()
            .gone
            .insert((resource.group.clone(), resource.plural.clone()));
    }

    /// Every apply of the object, a dry run and a settings apply too, fails with `status`, as
    /// admission or a field conflict fails it.
    pub(crate) fn fail_apply(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        status: Status,
    ) {
        self.state()
            .failing
            .insert(key(resource, namespace, name), status);
    }

    /// Every apply of the object that is not a dry run is made, and its answer is lost.
    pub(crate) fn lose_apply(&self, resource: &ApiResource, namespace: Option<&str>, name: &str) {
        self.state().losing.insert(key(resource, namespace, name));
    }

    /// Every apply of the object, a dry run too, answers with `warnings`, as Pod Security
    /// admission warns about the Pods of a namespace whose level changes.
    pub(crate) fn warn_apply(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        warnings: Vec<String>,
    ) {
        self.state()
            .warning
            .insert(key(resource, namespace, name), warnings);
    }

    /// The writes sent so far, in order.
    pub(crate) fn writes(&self) -> Vec<Write> {
        self.state().writes.clone()
    }

    fn read(&self, resource: &ApiResource) -> Result<MutexGuard<'_, State>, ClusterError> {
        let state = self.state();
        if state
            .refused
            .contains(&(resource.group.clone(), resource.plural.clone()))
        {
            return Err(status(
                403,
                "Forbidden",
                &format!("{} is forbidden", resource.plural),
            ));
        }
        Ok(state)
    }

    fn listed(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> Result<Vec<DynamicObject>, ClusterError> {
        let state = self.read(resource)?;
        if state
            .gone
            .contains(&(resource.group.clone(), resource.plural.clone()))
        {
            return Err(status(404, "NotFound", "404 page not found"));
        }
        Ok(state
            .objects
            .iter()
            .filter(|((group, plural, ns, _), _)| {
                *group == resource.group
                    && *plural == resource.plural
                    && namespace.is_none_or(|n| n == ns)
            })
            .map(|(_, object)| object)
            .filter(|o| selects(label_selector, o.metadata.labels.as_ref()))
            .map(|o| hidden(resource, o))
            .collect())
    }

    #[expect(
        clippy::significant_drop_tightening,
        reason = "a write holds the lock from its check to its change"
    )]
    fn applied(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        dry_run: bool,
        (field_manager, force): (&'static str, bool),
    ) -> Result<Written, ClusterError> {
        let mut state = self.state();
        let namespace = object.metadata.namespace.clone();
        let name = object.metadata.name.clone().unwrap_or_default();
        state.writes.push(Write {
            op: Op::Apply,
            kind: resource.kind.clone(),
            namespace: namespace.clone(),
            name: name.clone(),
            dry_run,
            field_manager: Some(field_manager),
            force,
        });
        let at = key(resource, namespace.as_deref(), &name);
        if let Some(failing) = state.failing.get(&at) {
            return Err(failing.clone().into());
        }
        if let Some(namespace) = &namespace {
            let namespaces = ApiResource::erase::<Namespace>(&());
            if !state
                .objects
                .contains_key(&key(&namespaces, None, namespace))
            {
                return Err(not_found(&namespaces, namespace));
            }
        }
        let warnings = state.warning.get(&at).cloned().unwrap_or_default();
        if dry_run {
            let found = state.objects.get(&at);
            return Ok(Written {
                uid: found.and_then(|f| f.metadata.uid.clone()),
                warnings,
                ..Written::default()
            });
        }
        let stored = state.store(resource, object.clone());
        if state.losing.contains(&at) {
            return Err(ClusterError::Transport("connection reset".to_owned()));
        }
        Ok(Written {
            warnings,
            ..written(&stored)
        })
    }

    #[expect(
        clippy::significant_drop_tightening,
        reason = "a write holds the lock from its check to its change"
    )]
    fn deleted(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        params: &DeleteParams,
    ) -> Result<Written, ClusterError> {
        let mut state = self.state();
        state.writes.push(Write {
            op: Op::Delete,
            kind: resource.kind.clone(),
            namespace: namespace.map(str::to_owned),
            name: name.to_owned(),
            dry_run: params.dry_run,
            field_manager: None,
            force: false,
        });
        let at = key(resource, namespace, name);
        let found = state
            .objects
            .get(&at)
            .ok_or_else(|| not_found(resource, name))?;
        let metadata = &found.metadata;
        let preconditions = params.preconditions.clone().unwrap_or_default();
        for (field, wanted, actual) in [
            ("UID", &preconditions.uid, &metadata.uid),
            (
                "ResourceVersion",
                &preconditions.resource_version,
                &metadata.resource_version,
            ),
        ] {
            if let Some(wanted) = wanted
                && Some(wanted) != actual.as_ref()
            {
                return Err(status(
                    409,
                    "Conflict",
                    &format!(
                        "Precondition failed: {field} in precondition: {wanted}, {field} in object meta: {}",
                        actual.as_deref().unwrap_or_default()
                    ),
                ));
            }
        }
        let answer = written(found);
        let waits = matches!(
            params.propagation_policy,
            Some(PropagationPolicy::Foreground)
        ) && state.objects.values().any(|o| {
            owners(o).any(|owner| {
                Some(&owner.uid) == answer.uid.as_ref() && owner.block_owner_deletion == Some(true)
            })
        });
        if !params.dry_run {
            let object = state.objects.remove(&at);
            if let Some(mut object) = object.filter(|_| waits) {
                object.metadata.deletion_timestamp = Some(Time(Timestamp::UNIX_EPOCH));
                state.objects.insert(at, object);
            }
        }
        Ok(answer)
    }

    /// Deletes the objects whose owner is gone or being deleted, then the owners that waited.
    pub(crate) fn collect_garbage(&self) {
        let mut state = self.state();
        let live: BTreeSet<String> = (state.objects.values())
            .filter(|o| o.metadata.deletion_timestamp.is_none())
            .filter_map(|o| o.metadata.uid.clone())
            .collect();
        state.objects.retain(|_, o| {
            o.metadata.deletion_timestamp.is_none() && owners(o).all(|r| live.contains(&r.uid))
        });
    }
}

fn owners(object: &DynamicObject) -> impl Iterator<Item = &OwnerReference> {
    object.metadata.owner_references.iter().flatten()
}

fn written(object: &DynamicObject) -> Written {
    Written {
        uid: object.metadata.uid.clone(),
        resource_version: object.metadata.resource_version.clone(),
        generation: object.metadata.generation,
        warnings: Vec::new(),
    }
}

impl State {
    /// Stores `object` with a new `resourceVersion`, keeping the `uid` of the object it
    /// replaces.
    fn store(&mut self, resource: &ApiResource, mut object: DynamicObject) -> DynamicObject {
        let at = key(
            resource,
            object.metadata.namespace.as_deref(),
            object.metadata.name.as_deref().unwrap_or_default(),
        );
        let before = self.objects.get(&at).map(|o| o.metadata.clone());
        self.counter += 1;
        let counter = self.counter;
        let metadata = &mut object.metadata;
        metadata.uid = Some(
            (before.as_ref().and_then(|b| b.uid.clone()))
                .unwrap_or_else(|| format!("uid-{counter}")),
        );
        metadata.resource_version = Some(counter.to_string());
        metadata.generation = Some(before.and_then(|b| b.generation).unwrap_or_default() + 1);
        self.objects.insert(at, object.clone());
        object
    }
}

impl Cluster for FakeCluster {
    fn version(&self) -> impl Future<Output = Result<String, ClusterError>> + Send {
        std::future::ready(Ok(self.version.clone()))
    }

    fn served_resources(
        &self,
    ) -> impl Future<Output = Result<Vec<ServedResource>, ClusterError>> + Send {
        std::future::ready(Ok(self.served.clone()))
    }

    fn get(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
    ) -> impl Future<Output = Result<Option<DynamicObject>, ClusterError>> + Send {
        std::future::ready(self.read(resource).map(|state| {
            state
                .objects
                .get(&key(resource, namespace, name))
                .map(|o| hidden(resource, o))
        }))
    }

    fn list(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> impl Future<Output = Result<Vec<DynamicObject>, ClusterError>> + Send {
        std::future::ready(self.listed(resource, namespace, label_selector))
    }

    fn list_metadata(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> impl Future<Output = Result<Vec<ObjectMeta>, ClusterError>> + Send {
        std::future::ready(
            self.listed(resource, namespace, label_selector)
                .map(|objects| objects.into_iter().map(|o| o.metadata).collect()),
        )
    }

    fn secret_data(
        &self,
        namespace: &str,
        name: &str,
    ) -> impl Future<Output = Result<Option<BTreeMap<String, Vec<u8>>>, ClusterError>> + Send {
        let secrets = ApiResource::erase::<Secret>(&());
        std::future::ready(self.read(&secrets).map(|state| {
            let secret: Secret = state
                .objects
                .get(&key(&secrets, Some(namespace), name))
                .map(|o| serde_json::to_value(o).and_then(serde_json::from_value))?
                .expect("a Secret");
            let data = secret.data.into_iter().flatten().map(|(k, v)| (k, v.0));
            let strings =
                (secret.string_data.into_iter().flatten()).map(|(k, v)| (k, v.into_bytes()));
            Some(data.chain(strings).collect())
        }))
    }

    fn apply(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        force: bool,
        dry_run: bool,
    ) -> impl Future<Output = Result<Written, ClusterError>> + Send {
        std::future::ready(self.applied(resource, object, dry_run, (FIELD_MANAGER, force)))
    }

    fn apply_settings(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        dry_run: bool,
    ) -> impl Future<Output = Result<Written, ClusterError>> + Send {
        std::future::ready(self.applied(resource, object, dry_run, (SETTINGS_FIELD_MANAGER, true)))
    }

    fn delete(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        params: &DeleteParams,
    ) -> impl Future<Output = Result<Written, ClusterError>> + Send {
        std::future::ready(self.deleted(resource, namespace, name, params))
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_types,
        reason = "the cases are objects as JSON, the shape the API server gives"
    )]
    use k8s_openapi::api::core::v1::ConfigMap;
    use kube_core::params::Preconditions;
    use serde_json::json;

    use super::*;

    fn object(value: serde_json::Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn config_map(namespace: &str, name: &str) -> DynamicObject {
        object(json!({
            "apiVersion": "v1", "kind": "ConfigMap",
            "metadata": {"name": name, "namespace": namespace},
        }))
    }

    fn with_namespace(namespace: &str) -> FakeCluster {
        let cluster = FakeCluster::new("v1.36.5+k3s1", Vec::new());
        cluster.put(
            &ApiResource::erase::<Namespace>(&()),
            object(
                json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": namespace}}),
            ),
        );
        cluster
    }

    /// Given an apply that admission refuses, when the engine dry-runs it, then the dry run fails
    /// with the refusal and nothing is stored.
    #[test]
    fn a_refused_dry_run_stores_nothing() {
        let cluster = with_namespace("demo");
        let maps = ApiResource::erase::<ConfigMap>(&());
        let refusal = Status::failure("denied by policy", "Invalid").with_code(422);
        cluster.fail_apply(&maps, Some("demo"), "settings", refusal.clone());
        let applied = ready(cluster.apply(&maps, &config_map("demo", "settings"), false, true));
        assert_eq!(applied, Err(refusal.into()));
        assert_eq!(cluster.object(&maps, Some("demo"), "settings"), None);
        let dry_runs: Vec<bool> = cluster.writes().iter().map(|w| w.dry_run).collect();
        assert_eq!(dry_runs, [true]);
    }

    /// Given an object in a namespace that does not exist, when it is applied, then the apply
    /// fails with `404`, as kube-apiserver answers.
    #[test]
    fn an_object_needs_its_namespace() {
        let cluster = with_namespace("demo");
        let maps = ApiResource::erase::<ConfigMap>(&());
        let applied = ready(cluster.apply(&maps, &config_map("other", "settings"), false, true));
        assert!(applied.is_err_and(|e| e.is_not_found()));
    }

    /// Given an object changed after the engine read it, when the engine deletes it with the
    /// `resourceVersion` it read, then the delete fails with `409` and the object stays. With the
    /// current one it goes, and a second delete finds it gone.
    #[test]
    fn a_delete_holds_to_its_preconditions() {
        let cluster = with_namespace("demo");
        let maps = ApiResource::erase::<ConfigMap>(&());
        let read = cluster.put(&maps, config_map("demo", "settings"));
        let read_written = written(&read);
        let applied =
            ready(cluster.apply(&maps, &config_map("demo", "settings"), false, false)).unwrap();
        assert_eq!(applied.uid, read.metadata.uid);
        assert_ne!(applied.resource_version, read.metadata.resource_version);
        let delete = |w: &Written| {
            let params = DeleteParams {
                preconditions: Some(Preconditions {
                    uid: w.uid.clone(),
                    resource_version: w.resource_version.clone(),
                }),
                ..DeleteParams::background()
            };
            ready(cluster.delete(&maps, Some("demo"), "settings", &params))
        };
        assert!(delete(&read_written).is_err_and(|e| e.is_conflict()));
        assert!(cluster.object(&maps, Some("demo"), "settings").is_some());
        assert!(delete(&applied).is_ok());
        assert!(delete(&applied).is_err_and(|e| e.is_not_found()));
    }

    /// Given a Secret, when it is read, then `get` and `list` answer it without its values, and
    /// `secret_data` answers them.
    #[test]
    fn only_secret_data_reads_a_secrets_values() {
        let cluster = with_namespace("demo");
        let secrets = ApiResource::erase::<Secret>(&());
        cluster.put(
            &secrets,
            object(json!({
                "apiVersion": "v1", "kind": "Secret",
                "metadata": {"name": "keys", "namespace": "demo"},
                "data": {"password": "aHVudGVyMg=="}, "stringData": {"user": "admin"},
            })),
        );
        let got = ready(cluster.get(&secrets, Some("demo"), "keys"))
            .unwrap()
            .unwrap();
        let listed = ready(cluster.list(&secrets, None, None)).unwrap();
        for read in [got, listed[0].clone()] {
            let secret: Secret = read.try_parse().unwrap();
            assert_eq!((secret.data, secret.string_data), (None, None));
        }
        let data = ready(cluster.secret_data("demo", "keys")).unwrap().unwrap();
        assert_eq!(
            data,
            BTreeMap::from([
                ("password".to_owned(), b"hunter2".to_vec()),
                ("user".to_owned(), b"admin".to_vec()),
            ])
        );
        assert_eq!(ready(cluster.secret_data("demo", "gone")), Ok(None));
    }
}
