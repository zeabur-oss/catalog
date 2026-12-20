//! What the program writes: one JSON event per line on stdout, and the outcome in the termination
//! message.

use std::io::Write as _;

use zeabur_catalog_engine::job::{Event, Outcome};

/// Where kubelet reads the termination message.
const TERMINATION_LOG: &str = "/dev/termination-log";
/// kubelet keeps at most this many bytes of the termination message.
const TERMINATION_LIMIT: usize = 4096;

/// Writes `event` as one line.
pub(crate) fn emit(event: &Event) {
    if let Ok(line) = serde_json::to_string(event) {
        let mut stdout = std::io::stdout().lock();
        // A closed stdout leaves the outcome, which goes to the termination message.
        stdout
            .write_all(format!("{line}\n").as_bytes())
            .and_then(|()| stdout.flush())
            .unwrap_or_default();
    }
}

/// Writes `outcome` to the termination message, shortening the failure's message to fit.
#[expect(
    clippy::print_stderr,
    reason = "the output module writes the program's output"
)]
pub(crate) fn finish(outcome: &Outcome) {
    let text = serde_json::to_string(&fitted(outcome)).unwrap_or_default();
    std::fs::write(TERMINATION_LOG, &text).unwrap_or_else(|e| {
        eprintln!("cannot write {TERMINATION_LOG}: {e}");
    });
}

/// `outcome`, with the failure's message cut from the front until its JSON fits kubelet's limit:
/// the last lines of a tool's output say why.
fn fitted(outcome: &Outcome) -> Outcome {
    let mut outcome = outcome.clone();
    loop {
        let size = serde_json::to_string(&outcome).map_or(0, |t| t.len());
        let over = size.saturating_sub(TERMINATION_LIMIT);
        match &mut outcome {
            Outcome::Failed { message, .. } if over > 0 && !message.is_empty() => {
                let mut cut = over.min(message.len());
                while !message.is_char_boundary(cut) {
                    cut += 1;
                }
                message.replace_range(..cut, "");
            }
            Outcome::Conflicts { conflicts, .. } if over > 0 && !conflicts.is_empty() => {
                conflicts.pop();
            }
            Outcome::Done
            | Outcome::Failed { .. }
            | Outcome::Conflicts { .. }
            | Outcome::Blocked { .. } => {
                return outcome;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use zeabur_catalog_engine::job::Step;

    use super::*;

    #[test]
    fn a_long_failure_keeps_its_last_lines_within_the_termination_limit() {
        let message = format!("{}\nError: the last line", "x".repeat(10_000));
        let outcome = fitted(&Outcome::Failed {
            release: "cert-manager".to_owned(),
            step: Step::Upgrade,
            message,
        });
        let text = serde_json::to_string(&outcome).unwrap();
        assert!(text.len() <= TERMINATION_LIMIT);
        let Outcome::Failed { message, .. } = outcome else {
            panic!("{outcome:?}");
        };
        assert!(message.ends_with("Error: the last line"));
    }
}
