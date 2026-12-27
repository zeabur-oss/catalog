#![doc = include_str!("../README.md")]

mod checks;
mod idle;
mod inventory;
mod load;
mod observation;
mod run;
mod s3;

pub mod components;
pub mod measurements;
pub mod templates;

use std::future::Future;
use std::pin::Pin;

use checks::Context;
pub use run::{Subject, run};
pub use s3::S3;

/// A failed cluster operation or assertion.
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// An asynchronous subject check.
type Check = for<'a> fn(&'a mut Context<'_>) -> Pin<Box<dyn Future<Output = Result> + Send + 'a>>;
