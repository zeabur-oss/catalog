//! Zeabur Catalog's command. Run it from the repository root; `zeabur-catalog help` lists the
//! subcommands.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

mod api;
mod budget;
mod check;
mod compat;
mod crosscheck;
mod dry_run;
mod e2e_list;
mod install;
mod lint;
mod measurements;
mod policy;
mod render;
mod secrets;
mod templates;
mod values;

#[derive(Parser)]
#[command(
    name = "zeabur-catalog",
    about = "Checks, publishes and installs the Zeabur Catalog"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Writes the static API of the release to `<out>/v3/` and checks it against its schemas.
    Api {
        /// The release version.
        #[arg(long)]
        version: String,
        #[arg(long, default_value = "out/api")]
        out: PathBuf,
        /// The Git commit the API names; by default the checkout's `HEAD`.
        #[arg(long)]
        commit: Option<String>,
        /// The image of the component Job for this release, by its digest.
        #[arg(long)]
        job_image: Option<String>,
        #[command(flatten)]
        cache: CacheArgs,
        /// Read charts and manifests only from the cache, and fail on one that is not in it.
        #[arg(long)]
        offline: bool,
    },
    /// Pulls the chart and downloads the manifests of every component release into the cache:
    /// what `api` reads.
    Fetch {
        #[command(flatten)]
        cache: CacheArgs,
    },
    /// Prints the problems of the catalog's files and fails if there are any.
    Check,
    /// Fails unless every file of the API in `<api>` passes the schemas of `<published>`, opened
    /// for new fields and values, and its own.
    Compat { published: PathBuf, api: PathBuf },
    /// Renders each release of each component on each Kubernetes version, and each template, and
    /// checks the objects.
    Render {
        #[arg(long, default_value = "out/render")]
        out: PathBuf,
        /// Only these components and templates.
        ids: Vec<String>,
    },
    /// Starts a local API server and sends it every object that `render` wrote with
    /// `--dry-run=server`. It fails on what the API server refuses, and on an update it refuses
    /// from the pull request's base.
    DryRun {
        #[arg(long, default_value = "out/render")]
        render: PathBuf,
    },
    /// Writes every template rendered with the values of its e2e run.
    Crosscheck {
        #[arg(long, default_value = "crosscheck.json")]
        out: PathBuf,
    },
    /// Prints the `sourceDigest` of each component or template directory.
    Digest {
        #[arg(required = true)]
        dirs: Vec<PathBuf>,
    },
    /// Writes `schema/v3/` from the types of `zeabur-catalog-format`.
    Schema,
    /// Prints, as one JSON object by template ID, the services that the manifests of each
    /// template give, as `templates/<id>.json` publishes them.
    Services,
    /// Prints the cluster test matrix for these IDs or a range of commits.
    E2eList {
        /// Cluster test tier.
        #[arg(long, value_enum, default_value = "smoke")]
        tier: Tier,
        /// Full-tier distributions, separated by commas.
        #[arg(long, value_delimiter = ',', requires = "tier")]
        distributions: Vec<String>,
        /// Measurements to compare against for the full tier.
        #[arg(long, requires = "tier")]
        measurements: Option<PathBuf>,
        /// Select what changed since this commit.
        #[arg(long, conflicts_with = "ids")]
        since: Option<String>,
        /// Component IDs, template IDs or trial names.
        ids: Vec<String>,
    },
    /// Merge and check full-tier measurements.
    Measurements {
        #[command(subcommand)]
        command: MeasurementCommand,
    },
    /// Installs catalog components or applies templates.
    Install(install::InstallArgs),
    /// Removes catalog components and prints their leftovers.
    Remove(install::ClusterArgs),
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Tier {
    Smoke,
    Full,
}

#[derive(Subcommand)]
enum MeasurementCommand {
    /// Replace observed environments and remove measurements with outdated inputs.
    Merge {
        /// Destination measurement directory.
        #[arg(long)]
        into: PathBuf,
        /// Observation files or directories.
        #[arg(required = true)]
        observations: Vec<PathBuf>,
    },
    /// Check the one-node idle memory budget.
    Budget {
        /// Measurement directory.
        #[arg(long, default_value = "measurements")]
        measurements: PathBuf,
        #[command(flatten)]
        cache: CacheArgs,
    },
}

#[derive(clap::Args)]
struct CacheArgs {
    /// The chart and manifest cache; by default `catalog` in the user's cache directory.
    #[arg(long)]
    cache: Option<PathBuf>,
}

impl CacheArgs {
    fn open(self, offline: bool) -> Result<render::Cache, String> {
        match self.cache {
            Some(dir) => Ok(render::Cache::at(dir, offline)),
            None if offline => Err("--offline needs --cache".to_owned()),
            None => render::Cache::user(),
        }
    }
}

fn main() -> ExitCode {
    let root = Path::new(".");
    let result = match Cli::parse().command {
        Command::Api {
            version,
            out,
            commit,
            job_image,
            cache,
            offline,
        } => cache
            .open(offline)
            .and_then(|cache| api(&version, &out, commit, job_image.as_deref(), &cache)),
        Command::Fetch { cache } => cache
            .open(false)
            .and_then(|cache| render::fetch(root, &cache)),
        Command::Check => check::check(root).and_then(|p| report(&p)),
        Command::Compat { published, api } => {
            compat::compat(&published, &api).and_then(|p| report(&p))
        }
        Command::Render { out, ids } => render::render(root, &ids, &out).and_then(|p| report(&p)),
        Command::DryRun { render } => dry_run::dry_run(root, &render).and_then(|p| report(&p)),
        Command::Crosscheck { out } => crosscheck::crosscheck(root, &out),
        Command::Digest { dirs } => digest(&dirs),
        Command::Schema => schema(),
        Command::Services => services(root),
        Command::E2eList {
            tier,
            distributions,
            measurements,
            since,
            ids,
        } => match tier {
            Tier::Full if since.is_some() => Err("--since applies to the smoke tier".to_owned()),
            Tier::Full => measurements::list(
                root,
                measurements
                    .as_deref()
                    .unwrap_or_else(|| Path::new("measurements")),
                &distributions,
                &ids,
            )
            .map_err(|e| e.to_string()),
            Tier::Smoke if !distributions.is_empty() || measurements.is_some() => {
                Err("--distributions and --measurements apply to the full tier".to_owned())
            }
            Tier::Smoke => e2e_list::list(root, since.as_deref(), &ids),
        },
        Command::Measurements { command } => match command {
            MeasurementCommand::Merge { into, observations } => {
                measurements::merge(root, &into, &observations).map_err(|e| e.to_string())
            }
            MeasurementCommand::Budget {
                measurements,
                cache,
            } => cache
                .open(false)
                .and_then(|cache| budget::check(root, &measurements, &cache)),
        },
        Command::Install(args) => install::install_command(root, args),
        Command::Remove(args) => install::remove_command(root, args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            output::error(&e);
            ExitCode::FAILURE
        }
    }
}

/// Prints each problem, and fails if there is one.
fn report<P: std::fmt::Display>(problems: &[P]) -> Result<(), String> {
    for problem in problems {
        output::error(&problem.to_string());
    }
    match problems.len() {
        0 => Ok(()),
        n => Err(format!("{n} problems")),
    }
}

fn api(
    version: &str,
    out: &Path,
    commit: Option<String>,
    job_image: Option<&str>,
    cache: &render::Cache,
) -> Result<(), String> {
    let dir = out.join(format!("v{}", api::MAJOR));
    let root = Path::new(".");
    let commit = match commit {
        Some(commit) => commit,
        None => api::commit(root)?,
    };
    api::write(root, version, &commit, job_image, &dir, cache)?;
    report(&api::check(
        &dir,
        &api::Schemas::read(&dir.join("schema"))?,
    )?)
}

fn digest(dirs: &[PathBuf]) -> Result<(), String> {
    for dir in dirs {
        let digest = zeabur_catalog_engine::digest::source_digest(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        output::print(&digest);
    }
    Ok(())
}

fn services(root: &Path) -> Result<(), String> {
    let catalog = zeabur_catalog_format::Catalog::read(root).map_err(|e| e.to_string())?;
    let mut all = std::collections::BTreeMap::new();
    for (id, dir) in &catalog.templates {
        let derived =
            zeabur_catalog_engine::template::services(id, dir).map_err(|e| e.to_string())?;
        if let Some(problem) = derived.problems.first() {
            return Err(format!("templates/{id}: {problem}"));
        }
        all.insert(id.as_str(), derived.services);
    }
    output::print(&serde_json::to_string(&all).map_err(|e| e.to_string())?);
    Ok(())
}

fn schema() -> Result<(), String> {
    for (name, text) in zeabur_catalog_format::schema::schemas() {
        let path = format!("schema/v3/{name}");
        std::fs::write(&path, text).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(())
}

mod output {
    #[expect(clippy::print_stderr, reason = "the output module of the command")]
    pub(crate) fn error(message: &str) {
        eprintln!("zeabur-catalog: {message}");
    }

    #[expect(clippy::print_stdout, reason = "the output module of the command")]
    pub(crate) fn print(line: &str) {
        println!("{line}");
    }

    #[expect(clippy::print_stderr, reason = "the output module of the command")]
    pub(crate) fn info(message: &str) {
        eprintln!("{message}");
    }
}
