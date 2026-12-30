//! An image reference as Docker and containerd read it [distribution-reference].
//!
//! The first segment is the registry when it has a dot, a port or an upper-case letter, or is
//! `localhost`, else the image is on Docker Hub, where a name of one segment is under `library/`.
//! `fixtures/image-names.json` has the cases, the same as in Zeabur.
//!
//! [distribution-reference]: https://github.com/distribution/reference/blob/v0.6.0/normalize.go

/// Docker Hub, as a reference names it.
const DOCKER_HUB: &str = "docker.io";
/// The longest repository a reference takes.
const REPOSITORY_MAX: usize = 255;

/// A parsed image reference.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ImageRef {
    /// The registry as the reference names it.
    pub(crate) registry: String,
    /// The repository: `library/nginx`.
    pub(crate) repository: String,
    /// The tag; `latest` when the reference has neither tag nor digest.
    pub(crate) tag: Option<String>,
    /// The digest, such as `sha256:…`.
    pub(crate) digest: Option<String>,
}

impl ImageRef {
    /// `image`, or `None` when a container runtime would not accept it.
    pub(crate) fn parse(image: &str) -> Option<Self> {
        // A bare image ID names no repository.
        if image.len() == 64 && is_lower_hex(image) {
            return None;
        }
        let (name, tag, digest) = split(image);
        let (registry, repository) = split_domain(name);
        if !valid_host(registry)
            || !valid_repository(&repository)
            || tag.is_some_and(|t| !valid_tag(t))
            || digest.is_some_and(|d| !valid_digest(d))
        {
            return None;
        }
        Some(Self {
            registry: registry.to_owned(),
            repository,
            tag: tag
                .or_else(|| digest.is_none().then_some("latest"))
                .map(str::to_owned),
            digest: digest.map(str::to_owned),
        })
    }

    /// What a pull asks the registry for: the digest, else the tag.
    pub(crate) fn manifest(&self) -> &str {
        self.digest
            .as_deref()
            .or(self.tag.as_deref())
            .unwrap_or("latest")
    }

    /// The host the registry API answers on.
    pub(crate) fn api_host(&self) -> &str {
        if self.registry == DOCKER_HUB {
            "registry-1.docker.io"
        } else {
            &self.registry
        }
    }
}

/// The name, tag and digest of `image` as it is written, checked or not.
pub(crate) fn split(image: &str) -> (&str, Option<&str>, Option<&str>) {
    let (rest, digest) = match image.split_once('@') {
        Some((rest, digest)) => (rest, Some(digest)),
        None => (image, None),
    };
    // A colon with a `/` after it is a registry's port.
    match rest.rsplit_once(':') {
        Some((name, tag)) if !tag.contains('/') => (name, Some(tag), digest),
        _ => (rest, None, digest),
    }
}

/// The registry and repository that `name`, without tag or digest, stands for.
fn split_domain(name: &str) -> (&str, String) {
    let (domain, path) = match name.split_once('/') {
        Some(("index.docker.io", path)) => (DOCKER_HUB, path),
        Some((first, path))
            if first == "localhost"
                || first.contains(['.', ':'])
                || first.bytes().any(|b| b.is_ascii_uppercase()) =>
        {
            (first, path)
        }
        _ => (DOCKER_HUB, name),
    };
    let repository = if domain == DOCKER_HUB && !path.contains('/') {
        format!("library/{path}")
    } else {
        path.to_owned()
    };
    (domain, repository)
}

/// A host name, an IPv4 address or a bracketed IPv6 address, with an optional port.
fn valid_host(host: &str) -> bool {
    let (address, port) = match host.strip_prefix('[') {
        Some(rest) => {
            let Some((address, after)) = rest.split_once(']') else {
                return false;
            };
            if address.is_empty() || !address.bytes().all(|b| b.is_ascii_hexdigit() || b == b':') {
                return false;
            }
            match after.strip_prefix(':') {
                Some(port) => (None, Some(port)),
                None if after.is_empty() => (None, None),
                None => return false,
            }
        }
        None => match host.split_once(':') {
            Some((address, port)) => (Some(address), Some(port)),
            None => (Some(host), None),
        },
    };
    address.is_none_or(|address| {
        address.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    }) && port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_repository(repository: &str) -> bool {
    repository.len() <= REPOSITORY_MAX
        && repository.split('/').all(|mut part| {
            loop {
                let rest =
                    part.trim_start_matches(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit());
                if rest == part {
                    return false;
                }
                if rest.is_empty() {
                    return true;
                }
                part = match rest.as_bytes() {
                    [b'-', ..] => rest.trim_start_matches('-'),
                    [b'_', b'_', ..] => rest.get(2..).unwrap_or_default(),
                    [b'.' | b'_', ..] => rest.get(1..).unwrap_or_default(),
                    _ => return false,
                };
            }
        })
}

fn valid_tag(tag: &str) -> bool {
    (1..=128).contains(&tag.len())
        && tag
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The algorithms that `go-digest` registers [go-digest].
///
/// [go-digest]: https://github.com/opencontainers/go-digest/blob/v1.0.0/algorithm.go
fn valid_digest(digest: &str) -> bool {
    digest.split_once(':').is_some_and(|(algorithm, hex)| {
        let length = match algorithm {
            "sha256" => 64,
            "sha384" => 96,
            "sha512" => 128,
            _ => return false,
        };
        hex.len() == length && is_lower_hex(hex)
    })
}

fn is_lower_hex(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Table {
        cases: Vec<Case>,
    }

    #[derive(serde::Deserialize)]
    struct Case {
        image: String,
        reads: Option<Reads>,
    }

    #[derive(Debug, PartialEq, Eq, serde::Deserialize)]
    struct Reads {
        registry: String,
        repository: String,
        tag: Option<String>,
        digest: Option<String>,
    }

    #[test]
    fn names_are_read_as_the_table_says() {
        let table: Table =
            serde_json::from_str(include_str!("../../../../fixtures/image-names.json")).unwrap();
        for case in table.cases {
            let read = ImageRef::parse(&case.image).map(|r| Reads {
                registry: r.registry,
                repository: r.repository,
                tag: r.tag,
                digest: r.digest,
            });
            assert_eq!(read, case.reads, "{:?}", case.image);
        }
    }

    #[test]
    fn docker_hub_has_its_own_api_host() {
        let host = |image| ImageRef::parse(image).map(|r| r.api_host().to_owned());
        assert_eq!(host("nginx"), Some("registry-1.docker.io".to_owned()));
        assert_eq!(host("ghcr.io/acme/web"), Some("ghcr.io".to_owned()));
    }
}
