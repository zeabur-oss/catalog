//! The order in which an installer applies the objects of a template with a setup Job: the
//! objects that [`Setup::gates`] names wait until the Job is complete.

use k8s_openapi::api::batch::v1::Job;
use serde::Deserialize;
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
use serde_json::Value;
use zeabur_catalog_format::template::{ObjectRef, Setup, Template};

use crate::readiness::{self, Reason};

/// The fields that name an object.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Named {
    #[serde(default)]
    api_version: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    metadata: Metadata,
}

#[derive(Debug, Default, Deserialize)]
struct Metadata {
    #[serde(default)]
    name: String,
}

/// Whether `reference` names `object`.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
pub fn names(reference: &ObjectRef, object: &Value) -> bool {
    let named = Named::deserialize(object).unwrap_or_default();
    named.api_version == reference.api_version
        && named.kind == reference.kind
        && named.metadata.name == reference.name
}

/// Whether `object`, an object of a template with `setup`, waits for the setup Job.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
pub fn is_gated(setup: &Setup, object: &Value) -> bool {
    setup.gates.iter().any(|gate| names(gate, object))
}

/// Whether `job`, the setup Job as the cluster has it, is complete: it has the condition
/// `Complete` with status `True`. A running Job is not complete, although kstatus counts it as
/// current.
#[must_use]
pub fn complete(job: Option<&Job>) -> bool {
    job.is_some_and(|job| readiness::job(job).reason == Reason::JobComplete)
}

/// The objects of `objects`, the render of `template`, that an installer applies now.
///
/// `job` is the setup Job as the cluster has it, or `None` before it exists. Without a complete
/// Job, these are all objects but the gated ones. With one, as on a reinstall or an update, they
/// are all objects.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
pub fn apply_now<'a>(
    template: &Template,
    objects: &'a [Value],
    job: Option<&Job>,
) -> Vec<&'a Value> {
    let open = complete(job);
    objects
        .iter()
        .filter(|object| {
            open || template
                .setup
                .as_ref()
                .is_none_or(|setup| !is_gated(setup, object))
        })
        .collect()
}
