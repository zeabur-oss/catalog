//! Read a local catalog API and download its manifests.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use k8s_openapi::jiff::Timestamp;
use sha2::{Digest, Sha256};
use zeabur_catalog_engine::snapshot::{self, Fetched, Snapshot};

/// Loads the API snapshot from the version directory containing `catalog.json`.
///
/// # Errors
///
/// The index cannot be read or the snapshot cannot be assembled.
pub fn load_snapshot(dir: &Path) -> Result<Snapshot, String> {
    let index = snapshot::index(&read(&dir.join("catalog.json"))?).map_err(|e| e.to_string())?;
    let fetched = Fetched {
        components: index
            .components
            .iter()
            .map(|entry| {
                let id = &entry.id;
                let file = dir.join(format!("components/{id}.json"));
                let decoded = read(&file).and_then(|bytes| {
                    snapshot::component(&index, id, &bytes).map_err(|e| e.to_string())?
                });
                (id.clone(), decoded)
            })
            .collect(),
        templates: index
            .templates
            .iter()
            .map(|entry| {
                let id = &entry.id;
                let file = dir.join(format!("templates/{id}.json"));
                let decoded = read(&file).and_then(|bytes| {
                    snapshot::template(&index, id, &bytes).map_err(|e| e.to_string())?
                });
                (id.clone(), decoded)
            })
            .collect(),
    };
    Snapshot::assemble(index, fetched, None, Timestamp::now()).map_err(|e| e.to_string())
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The catalog cache directory shared by the CLI and Kubernetes tests.
///
/// # Errors
///
/// No home or user cache directory is set.
pub fn cache_dir() -> Result<PathBuf, String> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".cache")))
    };
    base.map(|b| b.join("catalog"))
        .ok_or_else(|| "no cache directory: set HOME".to_owned())
}

/// Reads a cached manifest or fetches it into the cache.
///
/// # Errors
///
/// The manifest is missing in offline mode, or a download or write failed.
pub fn manifest(cache: &Path, offline: bool, url: &str) -> Result<Vec<u8>, String> {
    let dir = cache.join("manifests");
    let key: String = Sha256::digest(url.as_bytes())
        .iter()
        .flat_map(|b| [b >> 4, b & 0xF])
        .filter_map(|n| char::from_digit(u32::from(n), 16))
        .collect();
    let file = dir.join(key);
    if let Ok(data) = fs::read(&file) {
        return Ok(data);
    }
    if offline {
        return Err(format!(
            "{url} is not in the cache {}; fill it with zeabur-catalog fetch",
            cache.display()
        ));
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // curl can rewind a file between attempts, but not a pipe.
    let temporary =
        tempfile::NamedTempFile::new_in(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let failure = |detail: &str| {
        format!(
            "cannot fetch {url} (120 s per attempt, 150 s retry window): {detail}. Check connectivity and retry zeabur-catalog fetch with the same catalog"
        )
    };
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "15",
            "--max-time",
            "120",
            "--retry",
            "7",
            "--retry-max-time",
            "150",
            "--output",
        ])
        .arg(temporary.path())
        .args(["--", url])
        .output()
        .map_err(|e| failure(&e.to_string()))?;
    if !output.status.success() {
        return Err(failure(String::from_utf8_lossy(&output.stderr).trim()));
    }
    let data = read(temporary.path())?;
    temporary
        .persist(&file)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_fetch_does_not_cache_the_error() {
        let dir = tempfile::tempdir_in(".").unwrap();
        let input = dir.path().canonicalize().unwrap().join("test.yaml");
        let url = format!("file://{}", input.display());
        let error = manifest(dir.path(), false, &url).unwrap_err();
        assert!(
            error.contains(&url) && error.contains("120") && error.contains("retry"),
            "{error}"
        );
        assert!(manifest(dir.path(), true, &url).is_err());
        fs::write(&input, b"kind: Pod").unwrap();
        assert_eq!(manifest(dir.path(), false, &url).unwrap(), b"kind: Pod");
        assert_eq!(manifest(dir.path(), true, &url).unwrap(), b"kind: Pod");
    }
}
