#![doc = include_str!("../README.md")]

mod cluster;
mod failure;
mod jobs;
mod local;
mod run;
mod template;
mod wait;

pub use cluster::KubeCluster;
pub use jobs::{install_by_jobs, remove_by_jobs};
pub use local::{cache_dir, load_snapshot, manifest};
pub use run::{Run, RunError, install, remove};
pub use template::{AppliedTemplate, apply_template, delete_template, wait_template};
pub use wait::{ready, until};
