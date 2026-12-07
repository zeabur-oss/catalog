//! Full-tier profiles and measurement inputs.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use zeabur_catalog_format::api::{
    Environment, Kind, MeasuredDistribution, MeasurementFile, Platform, RunResult,
};
use zeabur_catalog_format::common::Distribution;
use zeabur_catalog_format::component::Component;

use crate::Result;

/// A distribution and node count in the full tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    /// Where the cluster runs.
    pub distribution: MeasuredDistribution,
    /// How many nodes it has.
    pub nodes: u32,
}

impl Profile {
    /// The profiles CI runs.
    pub const ALL: [Self; 5] = [
        Self {
            distribution: MeasuredDistribution::Kind(Kind::Kind),
            nodes: 1,
        },
        Self {
            distribution: MeasuredDistribution::Kind(Kind::Kind),
            nodes: 3,
        },
        Self {
            distribution: MeasuredDistribution::Host(Distribution::K3s),
            nodes: 1,
        },
        Self {
            distribution: MeasuredDistribution::Host(Distribution::Rke2),
            nodes: 1,
        },
        Self {
            distribution: MeasuredDistribution::Host(Distribution::Kubesolo),
            nodes: 1,
        },
    ];

    /// The name used by the shell and the matrix.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self.distribution {
            MeasuredDistribution::Kind(_) => "kind",
            MeasuredDistribution::Host(host) => host.as_str(),
        }
    }

    /// Whether this distribution covers a component trial.
    #[must_use]
    pub fn component(self, component: &Component) -> bool {
        match self.distribution {
            MeasuredDistribution::Kind(_) => true,
            MeasuredDistribution::Host(host) => component.distributions.contains(&host),
        }
    }

    /// Whether the profile runs templates on this architecture.
    #[must_use]
    pub fn templates(self, arch: &str) -> bool {
        self.name() == "kind" && self.nodes == 1 && arch == "amd64"
    }
}

/// The test pins in `config/kubernetes.yaml`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pins {
    e2e: Pin,
    k3s: Pin,
    rke2: Rke2,
    kubesolo: Pin,
    helm_controller: Pin,
}

/// A pinned version.
#[derive(Debug, Deserialize)]
struct Pin {
    version: String,
}

/// RKE2 and its test storage provisioner.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rke2 {
    version: String,
    local_path: Pin,
}

impl Pins {
    /// Reads the test pins.
    ///
    /// # Errors
    ///
    /// The file cannot be read or decoded.
    pub fn read(root: &Path) -> Result<Self> {
        Ok(serde_saphyr::from_str(&fs::read_to_string(
            root.join("config/kubernetes.yaml"),
        )?)?)
    }

    /// Inputs that identify a current run on this profile.
    #[must_use]
    pub fn environment(&self, profile: Profile, arch: &str) -> Environment {
        let (kubernetes_version, distribution_version, add_on) = match profile.distribution {
            MeasuredDistribution::Kind(_) => (Some(&self.e2e.version), None, None),
            MeasuredDistribution::Host(host) => match host {
                Distribution::K3s => (None, Some(&self.k3s.version), None),
                Distribution::Rke2 => (
                    None,
                    Some(&self.rke2.version),
                    Some(("local-path-provisioner", &self.rke2.local_path.version)),
                ),
                Distribution::Kubesolo => (
                    None,
                    Some(&self.kubesolo.version),
                    Some(("helm-controller", &self.helm_controller.version)),
                ),
                Distribution::Unknown => (None, None, None),
            },
        };
        Environment {
            distribution: profile.distribution,
            nodes: profile.nodes,
            platform: Platform {
                os: "linux".to_owned(),
                architecture: arch.to_owned(),
            },
            kubernetes_version: kubernetes_version.cloned(),
            distribution_version: distribution_version.cloned(),
            result: RunResult::Unknown,
            pods: Vec::new(),
            versions: Vec::new(),
            source_digest: None,
            dependencies: BTreeMap::new(),
            add_ons: add_on
                .into_iter()
                .map(|(name, version)| (name.to_owned(), version.clone()))
                .collect(),
            measured_on: String::new(),
        }
    }
}

/// Sets the versions and platform reported by the API server.
pub(crate) fn server(env: &mut Environment, git_version: &str, platform: &str) -> Result {
    let (os, arch) = platform
        .split_once('/')
        .ok_or("invalid Kubernetes platform")?;
    env.platform = Platform {
        os: os.to_owned(),
        architecture: arch.to_owned(),
    };
    let (version, _) = git_version.split_once('+').unwrap_or((git_version, ""));
    env.kubernetes_version = Some(version.to_owned());
    if matches!(env.distribution, MeasuredDistribution::Host(_)) {
        env.distribution_version = Some(
            git_version
                .split_once("+kubesolo-")
                .map_or(git_version, |(_, release)| release)
                .to_owned(),
        );
    }
    Ok(())
}

/// The identity used to replace a run in a measurement file.
#[must_use]
pub fn identity(env: &Environment) -> (&str, u32, &str, &str, Option<&str>, Option<&str>) {
    (
        Profile {
            distribution: env.distribution,
            nodes: env.nodes,
        }
        .name(),
        env.nodes,
        &env.platform.os,
        &env.platform.architecture,
        env.kubernetes_version.as_deref(),
        env.distribution_version.as_deref(),
    )
}

/// Whether a recorded run used the current inputs. Host pins imply the Kubernetes version.
#[must_use]
pub fn same_inputs(run: &Environment, want: &Environment) -> bool {
    run.distribution == want.distribution
        && run.nodes == want.nodes
        && run.platform == want.platform
        && want
            .kubernetes_version
            .as_ref()
            .is_none_or(|version| run.kubernetes_version.as_ref() == Some(version))
        && run.distribution_version == want.distribution_version
        && run.source_digest == want.source_digest
        && run.dependencies == want.dependencies
        && run.add_ons == want.add_ons
}

/// Reads a measurement if it exists, with the path in any error.
///
/// # Errors
///
/// A present file cannot be read or decoded.
pub fn read(path: &Path) -> Result<Option<MeasurementFile>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display()).into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display()).into()),
    }
}

/// Writes one measurement file with a newline.
///
/// # Errors
///
/// The file cannot be encoded or written.
pub fn write(path: &Path, file: &MeasurementFile) -> Result {
    fs::create_dir_all(path.parent().ok_or("measurement path needs a parent")?)?;
    let mut bytes = serde_json::to_vec_pretty(file)?;
    bytes.push(b'\n');
    fs::write(path, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_uses_the_servers_actual_versions_and_platform() {
        let pins = Pins::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
        let [_, kind, k3s, _, solo] = Profile::ALL;
        for (profile, git, kube, host) in [
            (kind, "v1.37.0", "v1.37.0", None),
            (k3s, "v1.37.2+k3s1", "v1.37.2", Some("v1.37.2+k3s1")),
            (solo, "v1.36.4+kubesolo-v1.3.1", "v1.36.4", Some("v1.3.1")),
        ] {
            let mut env = pins.environment(profile, "amd64");
            server(&mut env, git, "linux/arm64").unwrap();
            assert_eq!(
                identity(&env),
                (
                    profile.name(),
                    profile.nodes,
                    "linux",
                    "arm64",
                    Some(kube),
                    host
                )
            );
        }
    }
}
