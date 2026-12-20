//! The inputs of an install or removal through the component Jobs, and why one stops.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use tokio::time::Instant;
use zeabur_catalog_engine::cluster::ClusterError;
use zeabur_catalog_engine::inputs::Values;
use zeabur_catalog_engine::plan::PlanError;
use zeabur_catalog_engine::snapshot::Snapshot;
use zeabur_catalog_engine::steps::{self, Download, Manifests};
use zeabur_catalog_engine::template::RenderError;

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
    /// A manifest could not be read or verified.
    #[error("cannot read manifest {url}: {detail}")]
    Manifest {
        /// The manifest URL.
        url: String,
        /// The read or verification error.
        detail: String,
    },
    /// A Job or health check failed.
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

pub(crate) fn downloads(run: &Run<'_>, downloads: &[Download]) -> Result<Manifests, RunError> {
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
