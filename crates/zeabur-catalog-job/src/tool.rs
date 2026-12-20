//! Runs `helm`, `kubectl` and `curl`.

use std::collections::VecDeque;
use std::io::{BufRead as _, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;

/// How many of a tool's last output lines a failure keeps.
const KEPT_LINES: usize = 20;

/// Runs `command` and passes each line of its stdout and stderr to `line` as it comes.
///
/// # Errors
///
/// The command does not start or exits with a failure: its last lines of output.
pub(crate) fn stream(command: &mut Command, mut line: impl FnMut(&str)) -> Result<(), String> {
    let what = name(command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run {what}: {e}"))?;
    let (sender, lines) = mpsc::channel();
    let mut last = VecDeque::with_capacity(KEPT_LINES);
    thread::scope(|scope| {
        if let Some(stdout) = child.stdout.take() {
            let sender = sender.clone();
            scope.spawn(move || forward(stdout, &sender));
        }
        if let Some(stderr) = child.stderr.take() {
            let sender = sender.clone();
            scope.spawn(move || forward(stderr, &sender));
        }
        drop(sender);
        for text in lines {
            line(&text);
            if last.len() == KEPT_LINES {
                last.pop_front();
            }
            last.push_back(text);
        }
    });
    let status = child
        .wait()
        .map_err(|e| format!("cannot wait for {what}: {e}"))?;
    if status.success() {
        return Ok(());
    }
    let output: Vec<String> = last.into();
    Err(if output.is_empty() {
        format!("{what} failed: {status}")
    } else {
        output.join("\n")
    })
}

/// Runs `command` and returns its stdout.
///
/// # Errors
///
/// The command does not start or exits with a failure: its stderr.
pub(crate) fn capture(command: &mut Command) -> Result<Vec<u8>, String> {
    let what = name(command);
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {what}: {e}"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    Err(if stderr.is_empty() {
        format!("{what} failed: {}", output.status)
    } else {
        stderr.to_owned()
    })
}

/// Sends each line of `reader` until it ends or no one receives.
fn forward(reader: impl Read, sender: &mpsc::Sender<String>) {
    for text in BufReader::new(reader).lines().map_while(Result::ok) {
        if sender.send(text).is_err() {
            break;
        }
    }
}

fn name(command: &Command) -> String {
    let mut words = vec![command.get_program().to_string_lossy().into_owned()];
    words.extend(
        command
            .get_args()
            .take(1)
            .map(|a| a.to_string_lossy().into_owned()),
    );
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_ends_with_the_last_lines_of_the_tool() {
        let mut seen = Vec::new();
        let error = stream(
            Command::new("sh").args(["-c", "echo one; echo two >&2; exit 3"]),
            |l| seen.push(l.to_owned()),
        )
        .unwrap_err();
        seen.sort();
        assert_eq!(seen, ["one", "two"]);
        assert!(error.contains("two"), "{error}");
    }

    #[test]
    fn capture_returns_stdout_and_a_failure_returns_stderr() {
        let out = capture(Command::new("sh").args(["-c", "echo out; echo err >&2"])).unwrap();
        assert_eq!(out, b"out\n");
        let error = capture(Command::new("sh").args(["-c", "echo err >&2; exit 1"])).unwrap_err();
        assert_eq!(error, "err");
    }
}
