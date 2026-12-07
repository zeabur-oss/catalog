//! Ignored integration trials for every catalog directory.

use std::fs;
use std::path::{Path, PathBuf};

use libtest_mimic::{Arguments, Failed, Trial};
use zeabur_catalog_e2e::{Subject, run};

/// Makes a trial that opens a kubeconfig only when it runs.
fn trial(kind: &'static str, id: String) -> Trial {
    Trial::test(format!("{kind}::{id}"), move || {
        let subject = if kind == "component" {
            Subject::Component(&id)
        } else {
            Subject::Template(&id)
        };
        let runtime = tokio::runtime::Runtime::new().map_err(|e| Failed::from(e.to_string()))?;
        if let Some(reason) = runtime
            .block_on(run(subject))
            .map_err(|e| Failed::from(e.to_string()))?
        {
            #[expect(
                clippy::print_stdout,
                reason = "libtest reports the architecture skip with the trial output"
            )]
            {
                println!("skipped {kind}::{id}: {reason}");
            }
        }
        Ok(())
    })
    .with_ignored_flag(true)
}

/// Registers trial names in a stable order without opening the cluster.
fn trials(root: &Path) -> Result<Vec<Trial>, Box<dyn std::error::Error>> {
    let mut trials = Vec::new();
    for (dir, kind) in [("components", "component"), ("templates", "template")] {
        let mut ids = Vec::new();
        for entry in fs::read_dir(root.join(dir))? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                ids.push(entry.file_name().into_string().map_err(|path| {
                    format!("invalid subject directory {}", Path::new(&path).display())
                })?);
            }
        }
        ids.sort();
        trials.extend(ids.into_iter().map(|id| trial(kind, id)));
    }
    Ok(trials)
}

/// Runs ignored cluster trials through libtest-mimic.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut args = Arguments::from_args();
    args.test_threads = Some(1);
    libtest_mimic::run(&args, trials(&root)?).exit();
}
