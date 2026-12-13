#![doc = include_str!("../README.md")]

mod cluster;
mod local;
mod run;
mod template;
mod wait;

pub use cluster::KubeCluster;
pub use local::{cache_dir, load_snapshot, manifest};
pub use run::{Run, RunError, install, remove};
pub use template::{
    AppliedTemplate, apply_in_namespace, apply_template, create_template_namespace,
    delete_template, wait_template,
};
pub use wait::{ready, until};
