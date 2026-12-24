//! The calls the engine makes to one cluster, as one caller: the caller implements [`Cluster`]
//! over its own client and decides the rights. The engine makes no HTTP request of its own.

use std::collections::BTreeMap;
use std::future::Future;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube_core::params::DeleteParams;
use kube_core::{ApiResource, DynamicObject, Status};

use crate::objects::ServedResource;

#[cfg(test)]
pub(crate) mod fake;

/// One cluster, as the caller reads and writes it.
///
/// Every read is fresh. A Secret's `data` and `stringData` are left out of what [`Cluster::get`]
/// and [`Cluster::list`] answer: [`Cluster::secret_data`] is the only call that reads them.
pub trait Cluster: Send + Sync {
    /// kube-apiserver's `gitVersion`, from `/version`.
    fn version(&self) -> impl Future<Output = Result<String, ClusterError>> + Send;

    /// Every resource the cluster serves, in its preferred version, from discovery.
    fn served_resources(
        &self,
    ) -> impl Future<Output = Result<Vec<ServedResource>, ClusterError>> + Send;

    /// One object; `None` when the object or its API does not exist.
    fn get(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
    ) -> impl Future<Output = Result<Option<DynamicObject>, ClusterError>> + Send;

    /// The objects of `resource` in `namespace` (every namespace, or a cluster-scoped resource,
    /// when `None`) that match `label_selector`, as the `labelSelector` query parameter writes it.
    /// A `404` when the API does not exist.
    fn list(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> impl Future<Output = Result<Vec<DynamicObject>, ClusterError>> + Send;

    /// [`Cluster::list`], with only the metadata of each object, as a list of
    /// `PartialObjectMetadata` answers it.
    fn list_metadata(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> impl Future<Output = Result<Vec<ObjectMeta>, ClusterError>> + Send;

    /// The values of a Secret, `data` and `stringData` together; `None` when it does not exist.
    fn secret_data(
        &self,
        namespace: &str,
        name: &str,
    ) -> impl Future<Output = Result<Option<BTreeMap<String, Vec<u8>>>, ClusterError>> + Send;

    /// A server-side apply of `object` as [`crate::objects::FIELD_MANAGER`]. Without `force`, a
    /// field that another manager owns fails the write with `409 Conflict` [k8s-ssa]; with it,
    /// the write takes the field over. The engine forces only the places the caller takes over,
    /// [`crate::plan::Request::take_over`]. With `dry_run`, kube-apiserver validates and runs
    /// admission, and keeps nothing (`dryRun=All`) [k8s-dry-run].
    ///
    /// [k8s-ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#conflicts
    /// [k8s-dry-run]: https://kubernetes.io/docs/reference/using-api/api-concepts/#dry-run
    fn apply(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        force: bool,
        dry_run: bool,
    ) -> impl Future<Output = Result<Written, ClusterError>> + Send;

    /// A server-side apply of `object` as [`crate::objects::SETTINGS_FIELD_MANAGER`]. It sends
    /// the person's layer of a release, [`crate::plan::Op::ApplySettings`]. The caller decides
    /// whether it may take ownership of those fields from another manager. With `dry_run`, as
    /// [`Cluster::apply`].
    fn apply_settings(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        dry_run: bool,
    ) -> impl Future<Output = Result<Written, ClusterError>> + Send;

    /// A deletion with `params`, sent as they are: the propagation policy decides whether the
    /// object stays until its dependents are gone. kube-apiserver refuses the deletion with
    /// `409 Conflict` when the object's `uid`, or a `resourceVersion` the preconditions hold, is
    /// no longer the one given [k8s-delete-options], and with `404` when the object does not
    /// exist. The engine's preconditions hold only the `uid`, [`crate::plan::Op::Delete`].
    ///
    /// [k8s-delete-options]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/delete-options/
    fn delete(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        params: &DeleteParams,
    ) -> impl Future<Output = Result<Written, ClusterError>> + Send;
}

/// What a write left behind, from kube-apiserver's answer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Written {
    /// The object's `metadata.uid`.
    pub uid: Option<String>,
    /// The object's `metadata.resourceVersion`.
    pub resource_version: Option<String>,
    /// The object's `metadata.generation`, for the kinds that keep one.
    pub generation: Option<i64>,
    /// The text of each `Warning` header of the answer, a dry run's too: what Pod Security
    /// admission, a deprecated API or a `ValidatingAdmissionPolicy` says about a write it allows.
    pub warnings: Vec<String>,
}

/// Why a call to the cluster failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ClusterError {
    /// kube-apiserver answered with an error status.
    #[error("kube-apiserver answered {}: {}", .0.code, .0.message)]
    Status(Box<Status>),
    /// kube-apiserver could not be reached, or the connection failed.
    #[error("cannot reach kube-apiserver: {0}")]
    Transport(String),
    /// The answer could not be read.
    #[error("unexpected answer from kube-apiserver: {0}")]
    Decode(String),
}

impl ClusterError {
    /// kube-apiserver's status, when it answered.
    #[must_use]
    pub fn status(&self) -> Option<&Status> {
        match self {
            Self::Status(status) => Some(status),
            Self::Transport(_) | Self::Decode(_) => None,
        }
    }

    /// kube-apiserver refused the caller: `401 Unauthorized` or `403 Forbidden` [k8s-codes].
    ///
    /// [k8s-codes]: https://kubernetes.io/docs/reference/using-api/api-concepts/#http-status-codes
    #[must_use]
    pub fn is_refused(&self) -> bool {
        self.status().is_some_and(|s| matches!(s.code, 401 | 403))
    }

    /// The object, or its API, does not exist: `404 Not Found`.
    #[must_use]
    pub fn is_not_found(&self) -> bool {
        self.status().is_some_and(|s| s.code == 404)
    }

    /// The write conflicts with the object as it is: `409 Conflict`, for a field another
    /// manager owns or a precondition that does not hold.
    #[must_use]
    pub fn is_conflict(&self) -> bool {
        self.status().is_some_and(|s| s.code == 409)
    }
}

impl From<Status> for ClusterError {
    fn from(status: Status) -> Self {
        Self::Status(Box::new(status))
    }
}
