//! The CPU architectures of an image, as its registry lists them: the platforms of an image
//! index, or the configuration of one image. It asks the registry with `curl`, as the render
//! asks for charts and manifests.

use std::collections::BTreeSet;
use std::process::Command;
use std::time::Duration;
use std::{fs, thread};

use serde::Deserialize;

use super::Cache;
use super::image::ImageRef;

/// The media types of a manifest that the request accepts: an OCI or Docker index, then an OCI
/// or Docker image manifest.
const ACCEPT: &str = "application/vnd.oci.image.index.v1+json, \
    application/vnd.docker.distribution.manifest.list.v2+json, \
    application/vnd.oci.image.manifest.v1+json, \
    application/vnd.docker.distribution.manifest.v2+json";

/// The architectures of the Linux images that `image` names: each platform of an index, or the
/// one of an image manifest. Each image that has a digest is asked once; its answer stays in
/// `cache`.
pub(crate) fn architectures(cache: &Cache, image: &str) -> Result<BTreeSet<String>, String> {
    let file = cache.entry("images", &[image]);
    if image.contains('@')
        && let Ok(text) = fs::read_to_string(&file)
    {
        return Ok(text.lines().map(str::to_owned).collect());
    }
    let image_ref = ImageRef::parse(image).ok_or_else(|| format!("{image}: no image name"))?;
    let found = ask(&image_ref)?;
    if image.contains('@') {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = found
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(found)
}

/// A manifest: an index lists `manifests`, an image manifest names its `config`.
#[derive(Debug, Deserialize)]
struct Manifest {
    #[serde(default)]
    manifests: Vec<Descriptor>,
    #[serde(default)]
    config: Option<Descriptor>,
}

#[derive(Debug, Deserialize)]
struct Descriptor {
    #[serde(default)]
    digest: String,
    #[serde(default)]
    platform: Option<Platform>,
}

/// The platform of an index entry, and the fields of an image configuration that name it.
#[derive(Debug, Default, Deserialize)]
struct Platform {
    #[serde(default)]
    os: String,
    #[serde(default)]
    architecture: String,
}

/// The architectures that the registry lists for `image`.
fn ask(image: &ImageRef) -> Result<BTreeSet<String>, String> {
    let base = format!("https://{}/v2/{}", image.api_host(), image.repository);
    let mut token = None;
    let manifest = fetch(
        &format!("{base}/manifests/{}", image.manifest()),
        ACCEPT,
        &mut token,
    )?;
    let manifest: Manifest =
        serde_json::from_slice(&manifest).map_err(|e| format!("{base}: manifest: {e}"))?;
    let platforms = if let Some(config) = manifest.config.filter(|_| manifest.manifests.is_empty())
    {
        let blob = fetch(
            &format!("{base}/blobs/{}", config.digest),
            "*/*",
            &mut token,
        )?;
        let config: Platform =
            serde_json::from_slice(&blob).map_err(|e| format!("{base}: config: {e}"))?;
        vec![config]
    } else {
        manifest
            .manifests
            .into_iter()
            .filter_map(|m| m.platform)
            .collect()
    };
    Ok(platforms
        .into_iter()
        .filter(|p| p.os == "linux")
        .map(|p| p.architecture)
        .collect())
}

/// The body of `url`. On `401 Unauthorized` it asks the realm that the `Bearer` challenge
/// names for an anonymous token, and keeps it in `token`.
fn fetch(url: &str, accept: &str, token: &mut Option<String>) -> Result<Vec<u8>, String> {
    let mut response = get(url, accept, token.as_deref())?;
    if response.status == 401 && token.is_none() {
        *token = Some(anonymous_token(&response.challenge)?);
        response = get(url, accept, token.as_deref())?;
    }
    if response.status == 200 {
        Ok(response.body)
    } else {
        Err(format!(
            "{url}: HTTP {}. Check the image reference and registry access, then retry",
            response.status
        ))
    }
}

/// A response: its status, its `WWW-Authenticate` header and its body.
struct Response {
    status: u16,
    challenge: String,
    body: Vec<u8>,
}

/// The statuses that curl's `--retry` retries [curl-retry]. This module retries them itself,
/// because with `--retry` curl writes the body of every attempt to standard output.
///
/// [curl-retry]: https://curl.se/docs/manpage.html#--retry
const RETRY: [u16; 6] = [408, 429, 500, 502, 503, 504];

fn get(url: &str, accept: &str, token: Option<&str>) -> Result<Response, String> {
    let mut wait = Duration::from_secs(1);
    for _ in 0..4 {
        let response = get_once(url, accept, token)?;
        if !RETRY.contains(&response.status) {
            return Ok(response);
        }
        thread::sleep(wait);
        wait *= 2;
    }
    get_once(url, accept, token)
}

fn request(curl: &mut Command, url: &str) -> Result<Vec<u8>, String> {
    let failure = |detail: &str| {
        format!(
            "{url} (120 s per attempt): {detail}. Check registry access and retry the same render"
        )
    };
    let out = curl
        .args(["--connect-timeout", "15", "--max-time", "120"])
        .output()
        .map_err(|e| failure(&e.to_string()))?;
    if !out.status.success() {
        return Err(failure(String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

fn get_once(url: &str, accept: &str, token: Option<&str>) -> Result<Response, String> {
    let mut curl = Command::new("curl");
    // curl sends the Authorization header of -H to the host of the URL only, not to the host
    // of a redirect.
    curl.args(["-sSL", "--proto", "=https", "-H"])
        .arg(format!("Accept: {accept}"));
    if let Some(token) = token {
        curl.arg("-H").arg(format!("Authorization: Bearer {token}"));
    }
    curl.args([
        "-w",
        "\n%{http_code}\n%header{www-authenticate}",
        "--url",
        url,
    ]);
    let out = request(&mut curl, url)?;
    let mut parts = out.rsplitn(3, |b| *b == b'\n');
    let challenge = String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
    let status = String::from_utf8_lossy(parts.next().unwrap_or_default());
    let status = status
        .trim()
        .parse()
        .map_err(|e| format!("{url}: status {status}: {e}"))?;
    let body = parts.next().unwrap_or_default().to_vec();
    Ok(Response {
        status,
        challenge,
        body,
    })
}

/// The parameters of a `Bearer` challenge, such as `realm`, `service` and `scope`.
fn challenge_params(challenge: &str) -> Option<Vec<(String, String)>> {
    let mut rest = challenge.trim().strip_prefix("Bearer ")?.trim();
    let mut params = Vec::new();
    while !rest.is_empty() {
        let (key, after) = rest.split_once('=')?;
        let after = after.strip_prefix('"')?;
        let (value, after) = after.split_once('"')?;
        params.push((key.trim().to_owned(), value.to_owned()));
        rest = after.trim_start().trim_start_matches(',').trim_start();
    }
    Some(params)
}

#[derive(Deserialize)]
struct Token {
    #[serde(default)]
    token: String,
    #[serde(default)]
    access_token: String,
}

/// An anonymous pull token from the realm that `challenge` names.
fn anonymous_token(challenge: &str) -> Result<String, String> {
    let params =
        challenge_params(challenge).ok_or_else(|| format!("no Bearer challenge: {challenge:?}"))?;
    let realm = params
        .iter()
        .find(|(k, _)| k == "realm")
        .map(|(_, v)| v.clone())
        .ok_or_else(|| format!("a challenge without a realm: {challenge:?}"))?;
    if !realm.strip_prefix("https://").is_some_and(|address| {
        !address.is_empty()
            && !address.starts_with(['/', '?', '#'])
            && !address.contains(char::is_whitespace)
    }) {
        return Err("registry realm must be an HTTPS URL".to_owned());
    }
    let mut curl = Command::new("curl");
    curl.args([
        "-fsSL", "--proto", "=https", "--retry", "4", "-G", "--url", &realm,
    ]);
    for (key, value) in params.iter().filter(|(k, _)| k != "realm") {
        curl.arg("--data-urlencode").arg(format!("{key}={value}"));
    }
    let body = request(&mut curl, &realm)?;
    let token: Token = serde_json::from_slice(&body).map_err(|e| format!("{realm}: {e}"))?;
    Ok(if token.token.is_empty() {
        token.access_token
    } else {
        token.token
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_manifest_request_names_the_limit_and_next_step() {
        let url = "file:///unused";
        let error = get_once(url, ACCEPT, None).map(drop).unwrap_err();
        assert!(
            error.contains(url) && error.contains("120") && error.contains("retry"),
            "{error}"
        );
    }

    #[test]
    fn a_registry_realm_must_be_https_before_running_curl() {
        for realm in ["--help", "http://registry.example/token", "https://"] {
            let challenge = format!(r#"Bearer realm="{realm}""#);
            assert_eq!(
                anonymous_token(&challenge).unwrap_err(),
                "registry realm must be an HTTPS URL"
            );
        }
    }

    #[test]
    fn a_bearer_challenge_gives_its_parameters() {
        let challenge = r#"Bearer realm="https://auth.docker.io/token",service="registry.docker.io",scope="repository:library/busybox:pull""#;
        assert_eq!(
            challenge_params(challenge).unwrap(),
            [
                (
                    "realm".to_owned(),
                    "https://auth.docker.io/token".to_owned()
                ),
                ("service".to_owned(), "registry.docker.io".to_owned()),
                (
                    "scope".to_owned(),
                    "repository:library/busybox:pull".to_owned()
                ),
            ]
        );
        assert_eq!(challenge_params("Basic realm=\"x\""), None);
    }
}
