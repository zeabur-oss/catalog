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
    let source = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let fetched = Fetched {
        source: format!("file://{}/", source.display()),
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

/// Reads a cached manifest or fetches it into the cache. A `file://` URL, which names a file of a
/// local API, is read as it is.
///
/// # Errors
///
/// The manifest is missing in offline mode, or a download or write failed.
pub fn manifest(cache: &Path, offline: bool, url: &str) -> Result<Vec<u8>, String> {
    if let Some(path) = url.strip_prefix("file://") {
        return read(Path::new(path));
    }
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
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "15",
            "--max-time",
            "120",
            "--retry",
            "4",
            "--retry-max-time",
            "150",
            "--",
            url,
        ])
        .output()
        .map_err(|e| format!("curl {url}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "curl {url}: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::io::Write::write_all(&mut temporary, &output.stdout)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    temporary
        .persist(&file)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(output.stdout)
}
