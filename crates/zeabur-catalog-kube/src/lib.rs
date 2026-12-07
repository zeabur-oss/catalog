#![doc = include_str!("../README.md")]

mod cluster;
mod run;
mod template;
mod wait;

pub use cluster::KubeCluster;
pub use run::{Run, RunError, install, remove};
pub use template::{AppliedTemplate, apply_template, delete_template};
pub use wait::{ready, until};
