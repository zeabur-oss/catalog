//! Types that component files, template files and the API share.

use std::collections::BTreeMap;
use std::fmt;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The `apiVersion` of every component, template and app file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ApiVersion {
    /// `catalog.zeabur.com/v3`.
    #[serde(rename = "catalog.zeabur.com/v3")]
    V3,
    /// `catalog.zeabur.com/v4`.
    #[serde(rename = "catalog.zeabur.com/v4")]
    V4,
}

/// A CPU architecture, as the node label `kubernetes.io/arch` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Architecture {
    /// `amd64`.
    Amd64,
    /// `arm64`.
    Arm64,
    /// An architecture this reader does not know. An entry that names it is ignored.
    #[serde(other)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Unknown,
}

impl Architecture {
    /// The architectures that the catalog tests on. An `architectures` list that is absent means
    /// these.
    pub const TESTED: [Self; 2] = [Self::Amd64, Self::Arm64];

    /// The value of the node label (`amd64`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Amd64 => "amd64",
            Self::Arm64 => "arm64",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Architecture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A host distribution of Kubernetes that a component runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Distribution {
    /// K3s.
    K3s,
    /// RKE2.
    Rke2,
    /// KubeSolo.
    Kubesolo,
    /// A distribution this reader does not know. An entry that names it is ignored.
    #[serde(other)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Unknown,
}

impl Distribution {
    /// The name the files use (`k3s`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::K3s => "k3s",
            Self::Rke2 => "rke2",
            Self::Kubesolo => "kubesolo",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Distribution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A Pod Security Standard level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum PodSecurity {
    /// `restricted`.
    Restricted,
    /// `baseline`.
    Baseline,
    /// `privileged`.
    Privileged,
    /// A level this reader does not know. A component or template with it is not offered.
    #[serde(other)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Unknown,
}

impl PodSecurity {
    /// The name the files use (`restricted`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Restricted => "restricted",
            Self::Baseline => "baseline",
            Self::Privileged => "privileged",
            Self::Unknown => "unknown",
        }
    }
}

/// A component by id, or a capability: one component that provides it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Reference {
    /// `{component: <id>}`.
    #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::id"))]
    Component(String),
    /// `{capability: <name>}`.
    #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::name"))]
    Capability(String),
}

/// A name and a summary in English, with the summary in other languages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// One line.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::LINE)))]
    pub summary: String,
}

/// Text in other languages, by BCP 47 tag (`zh-TW`). `config/locales.yaml` lists the tags.
pub type Locales<T> = BTreeMap<String, T>;

/// The URL of each `LicenseRef-` licence's text, by its id in `license`.
pub type LicenseUrls = BTreeMap<String, String>;

/// What is wrong with the link of a `LicenseRef-` id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseUrlProblem {
    /// `license` uses the id, and `licenseUrls` has no URL for it.
    Unlinked {
        /// The `LicenseRef-` id.
        id: String,
    },
    /// `licenseUrls` has a URL for the id, and `license` does not use it.
    Unused {
        /// The `LicenseRef-` id.
        id: String,
    },
}

impl fmt::Display for LicenseUrlProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unlinked { id } => write!(f, "license {id} has no URL in licenseUrls"),
            Self::Unused { id } => write!(f, "licenseUrls names {id}, which license does not use"),
        }
    }
}

/// What is wrong with the links of `license`'s `LicenseRef-` ids.
#[must_use]
pub fn license_url_problems(license: &str, urls: &LicenseUrls) -> Vec<LicenseUrlProblem> {
    let used: Vec<&str> = license
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .map(|token| token.trim_end_matches('+'))
        .filter(|token| token.starts_with("LicenseRef-"))
        .collect();
    let unlinked =
        used.iter()
            .filter(|id| !urls.contains_key(**id))
            .map(|id| LicenseUrlProblem::Unlinked {
                id: (*id).to_owned(),
            });
    let unused = urls
        .keys()
        .filter(|id| !used.contains(&id.as_str()))
        .map(|id| LicenseUrlProblem::Unused { id: id.clone() });
    unlinked.chain(unused).collect()
}

/// A key of a Secret.
///
/// A component's reference names the namespace. A template's reference does not: the Secret is
/// in the template's namespace. The schema of each format holds this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SecretRef {
    /// The Secret's name.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::SECRET_NAME)))]
    pub name: String,
    /// The key.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = crate::schema::pattern::SECRET_KEY)))]
    pub key: String,
    /// The Secret's namespace. A component gives it; a template leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
}

/// How an installer makes a value instead of asking for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(tag = "type")]
pub enum Generate {
    /// `bytes` random bytes in `encoding`.
    #[serde(rename = "random")]
    Random {
        /// How many, 12 to 64.
        #[cfg_attr(feature = "schema", schemars(range(min = 12, max = 64)))]
        bytes: u8,
        /// How they are written.
        encoding: Encoding,
    },
    /// A free address in the cluster's Service CIDR, for a Service's fixed `ClusterIP`.
    #[serde(rename = "clusterIP")]
    ClusterIp,
    /// A type this reader does not know. The input is not filled in.
    #[serde(other)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Unknown,
}

/// How random bytes are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Encoding {
    /// Lowercase hexadecimal.
    Hex,
    /// base64url without padding.
    Base64url,
}

/// A workload kind that the catalog recognises by its labels or its rollout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum WorkloadKind {
    /// `DaemonSet`.
    DaemonSet,
    /// `Deployment`.
    Deployment,
    /// `StatefulSet`.
    StatefulSet,
    /// A kind this reader does not know. An entry that names it is ignored.
    #[serde(other)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::{LicenseUrlProblem, LicenseUrls, license_url_problems};

    fn urls(ids: &[&str]) -> LicenseUrls {
        ids.iter()
            .map(|id| ((*id).to_owned(), "https://example.com/license".to_owned()))
            .collect()
    }

    #[test]
    fn every_license_ref_needs_a_url() {
        let license = "(MIT OR LicenseRef-A) AND LicenseRef-B+";
        assert_eq!(
            license_url_problems(license, &urls(&["LicenseRef-A", "LicenseRef-B"])),
            []
        );
        assert_eq!(
            license_url_problems(license, &urls(&["LicenseRef-A"])),
            [LicenseUrlProblem::Unlinked {
                id: "LicenseRef-B".to_owned()
            }]
        );
    }

    #[test]
    fn a_url_needs_its_license_ref() {
        assert_eq!(
            license_url_problems("MIT", &urls(&["LicenseRef-A"])),
            [LicenseUrlProblem::Unused {
                id: "LicenseRef-A".to_owned()
            }]
        );
    }
}
