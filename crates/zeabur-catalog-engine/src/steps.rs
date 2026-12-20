//! The steps of an install or a removal: the objects each release of a component writes.
//!
//! A step holds the objects to server-side apply: the release's namespace with its Pod Security
//! labels, then the CRDs in a chart's `crds/` and a K3s/RKE2 `HelmChart` for it [k3s-helm], or the
//! objects of an inline release or of a manifest release's files. A step waits for the one before
//! it, because a release often uses the CRDs of an earlier one.
//!
//! The engine does no I/O: the caller downloads the files of each [`Download`], checks them with
//! [`verify`] and passes them in as [`Manifests`].
//!
//! [k3s-helm]: https://docs.k3s.io/add-ons/helm

#![expect(clippy::disallowed_types, reason = "Helm values of any chart's shape")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use k8s_openapi::api::core::v1::{Namespace, Secret};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::{ByteString, Resource};
use kube_core::DynamicObject;
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};
use zeabur_catalog_format::Contributions;
use zeabur_catalog_format::component::{HelmRelease, InlineRelease, Release};
use zeabur_catalog_format::input::{self, Scalar};
use zeabur_catalog_format::values::merge as merge_values;

use crate::inputs::{Resolved, SecretValue, inline_with_inputs};
use crate::install::{Refusal, broken};
use crate::namespace::is_system_namespace;
use crate::objects::{
    CATALOG_VERSION, CHART_NAMESPACE, COMPONENT, FIELD_MANAGER, FailurePolicy, HelmChart,
    HelmChartConfig, HelmChartConfigSpec, HelmChartSpec, INPUTS, MANAGED_BY, MANAGED_BY_ZEABUR,
    RELEASE, SETTINGS_FIELD_MANAGER, SOURCE_DIGEST,
};
use crate::pod_security::Level;
use crate::snapshot::ComponentFile;

/// One release to apply.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The component.
    pub component: String,
    /// The release's name in the component file, or the name the caller gives its own step.
    pub release: String,
    /// The objects to apply, in order.
    pub objects: Vec<Desired>,
    /// CRDs, as `plural.group`: when every one exists and the engine did not write it, the step
    /// is left out.
    pub skip_if_present: Vec<String>,
}

/// The text of each file of the manifest releases, by URL.
pub type Manifests = BTreeMap<String, Arc<str>>;

/// One file of a manifest release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    /// Its URL.
    pub url: String,
    /// The hex SHA-256 the catalog lists for it.
    pub sha256: String,
}

/// One object to apply.
#[derive(Debug, Clone, PartialEq)]
pub struct Desired {
    /// The object; `types` is always set.
    pub object: DynamicObject,
    /// The namespace it goes in when its kind is namespaced and it names none.
    pub namespace: String,
    /// The field manager that writes it: [`FIELD_MANAGER`], or [`SETTINGS_FIELD_MANAGER`] for
    /// the person's layer.
    pub field_manager: &'static str,
}

/// The files the manifest releases of `file` install, and the files of the CRDs of its charts.
///
/// # Errors
///
/// The catalog lists no `sha256` digest for a URL.
pub fn downloads(file: &ComponentFile) -> Result<Vec<Download>, Refusal> {
    let mut downloads = Vec::new();
    for release in &file.declaration.releases {
        let Release::Manifest(release) = release else {
            continue;
        };
        for (index, url) in release.resolved_urls().into_iter().enumerate() {
            let Some(sha256) = release
                .url_digests
                .get(index)
                .and_then(|d| d.strip_prefix("sha256:"))
            else {
                return Err(Refusal::Broken {
                    component: file.id.clone(),
                    message: format!("it lists no sha256 digest for {url}"),
                });
            };
            downloads.push(Download {
                url,
                sha256: sha256.to_ascii_lowercase(),
            });
        }
    }
    for crds in &file.crds {
        downloads.push(Download {
            url: crds.url.clone(),
            sha256: crds.sha256.clone(),
        });
    }
    Ok(downloads)
}

/// The text of a downloaded file when its SHA-256 is the catalog's.
///
/// # Errors
///
/// The digest differs, or the file is not UTF-8.
pub fn verify(download: &Download, bytes: Vec<u8>) -> Result<String, String> {
    let got: String = Sha256::digest(&bytes)
        .iter()
        .flat_map(|b| [b >> 4, b & 0xF])
        .filter_map(|n| char::from_digit(u32::from(n), 16))
        .collect();
    if got != download.sha256 {
        return Err(format!(
            "{} has sha256 {got}, and Zeabur Catalog lists {}",
            download.url, download.sha256
        ));
    }
    String::from_utf8(bytes).map_err(|_e| format!("{} is not UTF-8 text", download.url))
}

/// The steps of one component alone, with the files of its manifest releases and the person's
/// settings in `inputs`.
///
/// A chart release writes the person's layer as a `HelmChartConfig` with the name of its
/// `HelmChart`, before the chart, so the first install has it. A removal deletes the objects of
/// [`removal_steps_of`] in reverse; the Secrets stay.
///
/// Each namespace gets `namespace_labels` too. The caller's own steps of the component, `extra`,
/// come after its releases.
///
/// Each Secret goes in the step of the first release in its namespace, or the first step, after
/// the namespace and before the release, so a chart finds it.
///
/// # Errors
///
/// A release does not read, or a file of `manifests` is missing.
pub fn steps_of(
    file: &ComponentFile,
    catalog_version: &str,
    manifests: &Manifests,
    inputs: &Resolved,
    contributions: &Contributions,
    namespace_labels: &BTreeMap<String, String>,
    extra: &[Step],
) -> Result<Vec<Step>, Refusal> {
    let mut steps = release_steps(
        file,
        catalog_version,
        file.declaration.releases.iter(),
        manifests,
        inputs,
        namespace_labels,
        |chart| {
            let mut objects = Vec::new();
            if let Some(own) = inputs
                .releases
                .iter()
                .find(|r| r.release == chart.name && r.write)
            {
                objects.push((config_of(chart, &own.layer)?, SETTINGS_FIELD_MANAGER));
            }
            objects.push((chart_of(file, chart, contributions)?, FIELD_MANAGER));
            Ok(objects)
        },
    )?;
    steps.extend_from_slice(extra);
    Ok(steps)
}

/// The steps of `file` that a removal deletes.
///
/// They are those of [`steps_of`] with no settings and no contributions, and the
/// `HelmChartConfig` of each chart release's layer, which a later install would otherwise read
/// back. A config that is not on the cluster is not deleted. The caller's own steps of the
/// component, `extra`, come last.
///
/// # Errors
///
/// A release does not read, or a file of `manifests` is missing.
pub fn removal_steps_of(
    file: &ComponentFile,
    catalog_version: &str,
    manifests: &Manifests,
    namespace_labels: &BTreeMap<String, String>,
    extra: &[Step],
) -> Result<Vec<Step>, Refusal> {
    let mut steps = release_steps(
        file,
        catalog_version,
        file.declaration.releases.iter(),
        manifests,
        &Resolved::default(),
        namespace_labels,
        |chart| {
            Ok(vec![
                (config_of(chart, &Map::new())?, SETTINGS_FIELD_MANAGER),
                (
                    chart_of(file, chart, &Contributions::default())?,
                    FIELD_MANAGER,
                ),
            ])
        },
    )?;
    steps.extend_from_slice(extra);
    Ok(steps)
}

/// The steps of the given releases, in declaration order. `chart_objects` gives the objects of a
/// Helm release, each with its field manager.
pub(crate) fn release_steps<'a>(
    file: &ComponentFile,
    catalog_version: &str,
    releases: impl Iterator<Item = &'a Release> + Clone,
    manifests: &Manifests,
    inputs: &Resolved,
    namespace_labels: &BTreeMap<String, String>,
    chart_objects: impl Fn(&HelmRelease) -> Result<Vec<(DynamicObject, &'static str)>, String>,
) -> Result<Vec<Step>, Refusal> {
    let broken = broken(&file.id);
    let level = Level::of(file.declaration.security.pod_security)
        .ok_or_else(|| broken("its Pod Security level is unknown".to_owned()))?;
    let release_namespaces: Vec<&str> = releases.clone().filter_map(Release::namespace).collect();
    let mut secrets = secrets(&inputs.secrets);
    let mut namespaces = BTreeSet::new();
    let mut steps = Vec::new();
    for (index, release) in releases.enumerate() {
        let (Some(name), Some(release_namespace)) = (release.name(), release.namespace()) else {
            return Err(broken(
                "it has a release of a type this version does not know".to_owned(),
            ));
        };
        let mut objects = Vec::new();
        if namespaces.insert(release_namespace.to_owned())
            && let Some(namespace) = namespace(release_namespace, level, namespace_labels)
        {
            objects.push(Desired {
                object: dynamic(&namespace).map_err(broken)?,
                namespace: String::new(),
                field_manager: FIELD_MANAGER,
            });
        }
        let here: Vec<Secret> = if index == 0 {
            let homeless = |s: &Secret| {
                !release_namespaces
                    .iter()
                    .any(|r| Some(*r) == s.metadata.namespace.as_deref())
            };
            let (here, rest) = secrets.into_iter().partition(|s| {
                s.metadata.namespace.as_deref() == Some(release_namespace) || homeless(s)
            });
            secrets = rest;
            here
        } else {
            let (here, rest) = secrets
                .into_iter()
                .partition(|s| s.metadata.namespace.as_deref() == Some(release_namespace));
            secrets = rest;
            here
        };
        let mut made = here
            .iter()
            .map(|s| dynamic(s).map(|o| (o, FIELD_MANAGER)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(broken)?;
        match release {
            Release::Helm(chart) => {
                made.extend(
                    chart_crds(file, &chart.name, manifests)
                        .map_err(broken)?
                        .into_iter()
                        .map(|o| (o, FIELD_MANAGER)),
                );
                made.extend(chart_objects(chart).map_err(broken)?);
            }
            Release::Inline(inline) => made.extend(
                inline_objects(file, inline, inputs)
                    .map_err(broken)?
                    .into_iter()
                    .map(|o| (o, FIELD_MANAGER)),
            ),
            Release::Manifest(manifest) => made.extend(
                manifest_objects(&release_namespaces, &manifest.resolved_urls(), manifests)
                    .map_err(broken)?
                    .into_iter()
                    .map(|o| (o, FIELD_MANAGER)),
            ),
            Release::Unknown => {}
        }
        objects.extend(made.into_iter().map(|(mut object, field_manager)| {
            mark(&mut object.metadata, file, name, catalog_version);
            Desired {
                object,
                namespace: release_namespace.to_owned(),
                field_manager,
            }
        }));
        steps.push(Step {
            component: file.id.clone(),
            release: name.to_owned(),
            objects,
            skip_if_present: release.skip_if_present().to_vec(),
        });
    }
    Ok(steps)
}

/// The CRDs Helm installs from the `crds/` of the chart of the Helm release `release`, once and
/// never again. The engine writes them with the chart, so an update writes them again.
fn chart_crds(
    file: &ComponentFile,
    release: &str,
    manifests: &Manifests,
) -> Result<Vec<DynamicObject>, String> {
    let Some(found) = file.crds.iter().find(|c| c.release == release) else {
        return Ok(Vec::new());
    };
    let text = manifests
        .get(&found.url)
        .ok_or_else(|| format!("{} was not downloaded", found.url))?;
    objects_of(text)
}

/// The objects of a manifest release's files at `urls`, without the component's namespaces
/// (`namespaces`): each is written once, with its Pod Security level.
fn manifest_objects(
    namespaces: &[&str],
    urls: &[String],
    manifests: &Manifests,
) -> Result<Vec<DynamicObject>, String> {
    let mut objects = Vec::new();
    for url in urls {
        let text = manifests
            .get(url)
            .ok_or_else(|| format!("{url} was not downloaded"))?;
        objects.extend(objects_of(text)?);
    }
    objects.retain(|o| {
        o.types.as_ref().is_none_or(|t| t.kind != Namespace::KIND)
            || !namespaces
                .iter()
                .any(|n| o.metadata.name.as_deref() == Some(*n))
    });
    Ok(objects)
}

/// The Secrets of the keys that have a value: the keys that share a Secret are its keys.
fn secrets(keys: &[SecretValue]) -> Vec<Secret> {
    let mut secrets: Vec<Secret> = Vec::new();
    for r in keys {
        let (at, Some(value)) = (&r.secret.secret_ref, &r.value) else {
            continue;
        };
        let namespace = at.namespace.clone().unwrap_or_default();
        let index = secrets
            .iter()
            .position(|s| {
                s.metadata.name.as_ref() == Some(&at.name)
                    && s.metadata.namespace.as_ref() == Some(&namespace)
            })
            .unwrap_or_else(|| {
                secrets.push(Secret {
                    metadata: ObjectMeta {
                        name: Some(at.name.clone()),
                        namespace: Some(namespace.clone()),
                        ..ObjectMeta::default()
                    },
                    ..Secret::default()
                });
                secrets.len() - 1
            });
        if let Some(secret) = secrets.get_mut(index) {
            secret
                .data
                .get_or_insert_default()
                .insert(at.key.clone(), ByteString(value.clone().into_bytes()));
        }
    }
    secrets
}

/// The `HelmChart` of a Helm release: the catalog's layer, its values with the contributions.
pub(crate) fn chart_of(
    file: &ComponentFile,
    release: &HelmRelease,
    contributions: &Contributions,
) -> Result<DynamicObject, String> {
    let mut values = release.values.clone();
    merge_values(&mut values, contributions.to(&file.id, &release.name));
    dynamic(&helm_chart(release, &values)?)
}

/// The person's layer of a Helm release: the `spec.values` of a `HelmChartConfig` with the name
/// of its `HelmChart`, which helm-controller applies over the chart's values [k3s-config]. Only
/// [`SETTINGS_FIELD_MANAGER`] writes it.
///
/// [k3s-config]: https://docs.k3s.io/add-ons/helm#customizing-packaged-components-with-helmchartconfig
pub(crate) fn config_of(
    release: &HelmRelease,
    layer: &Map<String, Value>,
) -> Result<DynamicObject, String> {
    dynamic(&HelmChartConfig {
        metadata: ObjectMeta {
            name: Some(release.helm_name().to_owned()),
            namespace: Some(CHART_NAMESPACE.to_owned()),
            ..ObjectMeta::default()
        },
        spec: HelmChartConfigSpec {
            values: Some(layer.clone()),
            ..HelmChartConfigSpec::default()
        },
    })
}

/// `object` as a [`DynamicObject`], with its `apiVersion` and `kind`: the plan's working object,
/// an untyped edge that holds a step's object of any kind.
///
/// # Errors
///
/// `object` does not serialize as a Kubernetes object.
pub fn dynamic<K: Resource + Serialize>(object: &K) -> Result<DynamicObject, String> {
    let mut value = serde_json::to_value(object).map_err(|e| e.to_string())?;
    if let Value::Object(fields) = &mut value {
        fields.insert("apiVersion".to_owned(), K::API_VERSION.into());
        fields.insert("kind".to_owned(), K::KIND.into());
    }
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// The namespace labels of the Pod Security modes.
pub const POD_SECURITY_MODES: [&str; 3] = [Level::ENFORCE, Level::AUDIT, Level::WARN];

/// A namespace with its Pod Security level in every mode [pss], and the caller's `labels`.
/// `audit` and `warn` also check workload objects, so a cluster default stricter than the level
/// would flag each one.
///
/// `None` for a namespace Kubernetes keeps for itself, such as `kube-system`: it exists, and its
/// pods need more than a component's level.
///
/// [pss]: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces
#[must_use]
pub fn namespace(name: &str, level: Level, labels: &BTreeMap<String, String>) -> Option<Namespace> {
    if is_system_namespace(name) {
        return None;
    }
    Some(Namespace {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            labels: Some(
                POD_SECURITY_MODES
                    .into_iter()
                    .map(|mode| (mode.to_owned(), level.as_str().to_owned()))
                    .chain(labels.iter().map(|(k, v)| (k.clone(), v.clone())))
                    .collect(),
            ),
            ..ObjectMeta::default()
        },
        ..Namespace::default()
    })
}

/// What a chart release installs.
#[derive(Debug, Clone, Copy)]
pub struct ChartRelease<'a> {
    /// The Helm release name.
    pub name: &'a str,
    /// The chart's name in `repo`, or an OCI reference.
    pub chart: &'a str,
    /// The HTTP chart repository.
    pub repo: Option<&'a str>,
    /// The chart version.
    pub version: &'a str,
    /// The release's namespace.
    pub namespace: &'a str,
}

/// A chart release as a `HelmChart` with `values`.
///
/// `failurePolicy: abort` keeps a failed install or upgrade as it is, for a person to see, rather
/// than helm-controller's default of uninstalling and installing again.
///
/// # Errors
///
/// `values` do not serialize as YAML.
pub fn chart_object(
    chart: &ChartRelease<'_>,
    values: &Map<String, Value>,
) -> Result<HelmChart, String> {
    let values_content = values_content(values)?;
    Ok(HelmChart {
        metadata: ObjectMeta {
            name: Some(chart.name.to_owned()),
            namespace: Some(CHART_NAMESPACE.to_owned()),
            ..ObjectMeta::default()
        },
        spec: HelmChartSpec {
            chart: chart.chart.to_owned(),
            repo: chart.repo.map(str::to_owned),
            version: Some(chart.version.to_owned()),
            target_namespace: Some(chart.namespace.to_owned()),
            failure_policy: Some(FailurePolicy::Abort),
            values_content,
        },
        status: None,
    })
}

/// `values` as YAML; `None` for no values.
pub(crate) fn values_content(values: &Map<String, Value>) -> Result<Option<String>, String> {
    if values.is_empty() {
        return Ok(None);
    }
    yaml_values(values).map(Some)
}

pub(crate) fn yaml_values(values: &Map<String, Value>) -> Result<String, String> {
    serde_saphyr::to_string(values).map_err(|e| e.to_string())
}

fn helm_chart(release: &HelmRelease, values: &Map<String, Value>) -> Result<HelmChart, String> {
    chart_object(
        &ChartRelease {
            name: release.helm_name(),
            chart: &release.chart,
            repo: release.repo.as_deref(),
            version: &release.version,
            namespace: &release.namespace,
        },
        values,
    )
}

/// The objects of an inline release, patched by the values `inputs` holds for it and annotated
/// with them as [`INPUTS`]. Without its values in `inputs`, as for a removal, or with values that
/// have problems, which [`crate::install::Install::missing`] refuses, the objects as the file
/// writes them.
fn inline_objects(
    file: &ComponentFile,
    release: &InlineRelease,
    inputs: &Resolved,
) -> Result<Vec<DynamicObject>, String> {
    let objects = objects_of(&release.manifests)?;
    let Some(own) = inputs
        .releases
        .iter()
        .find(|r| r.component == file.id && r.release == release.name)
        .filter(|r| r.problems.is_empty())
    else {
        return Ok(objects);
    };
    let values: BTreeMap<String, Scalar> =
        serde_json::from_value(Value::Object(own.layer.clone())).map_err(|e| e.to_string())?;
    let mut documents = objects
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    input::apply(&mut documents, &release.inputs, &values).map_err(|e| e.to_string())?;
    let annotation = Value::Object(own.layer.clone()).to_string();
    documents
        .into_iter()
        .map(|document| {
            let mut object: DynamicObject =
                serde_json::from_value(document).map_err(|e| e.to_string())?;
            object
                .metadata
                .annotations
                .get_or_insert_default()
                .insert(INPUTS.to_owned(), annotation.clone());
            Ok(object)
        })
        .collect()
}

/// The first object of each inline release of `file` that has inputs, by release name: the object
/// whose [`INPUTS`] annotation a later install reads back.
pub(crate) fn input_holders(file: &ComponentFile) -> Vec<(String, Desired)> {
    file.declaration
        .releases
        .iter()
        .filter_map(inline_with_inputs)
        .filter_map(|release| {
            let object = objects_of(&release.manifests).ok()?.into_iter().next()?;
            Some((
                release.name.clone(),
                Desired {
                    object,
                    namespace: release.namespace.clone(),
                    field_manager: FIELD_MANAGER,
                },
            ))
        })
        .collect()
}

/// The objects of a YAML stream: a manifest release's files, which hold any kind. The documents
/// are read as values, an untyped edge, then become the plan's [`DynamicObject`]s.
fn objects_of(text: &str) -> Result<Vec<DynamicObject>, String> {
    let documents: Vec<Value> = serde_saphyr::from_multiple(text).map_err(|e| e.to_string())?;
    let mut objects = Vec::new();
    for document in documents.into_iter().filter(|d| !d.is_null()) {
        let object: DynamicObject = serde_json::from_value(document).map_err(|e| e.to_string())?;
        if object.types.is_none() || object.metadata.name.is_none() {
            return Err("an object has no kind or name".to_owned());
        }
        objects.push(object);
    }
    Ok(objects)
}

/// Labels an object as the release's.
pub fn label_release(metadata: &mut ObjectMeta, component: &str, release: &str) {
    metadata.labels.get_or_insert_default().extend([
        (MANAGED_BY.to_owned(), MANAGED_BY_ZEABUR.to_owned()),
        (COMPONENT.to_owned(), component.to_owned()),
        (RELEASE.to_owned(), release.to_owned()),
    ]);
}

/// Labels an object as the release's and annotates it with the catalog file it came from.
pub(crate) fn mark(
    metadata: &mut ObjectMeta,
    file: &ComponentFile,
    release: &str,
    catalog_version: &str,
) {
    label_release(metadata, &file.id, release);
    metadata.annotations.get_or_insert_default().extend([
        (SOURCE_DIGEST.to_owned(), file.source_digest.clone()),
        (CATALOG_VERSION.to_owned(), catalog_version.to_owned()),
    ]);
}

#[cfg(test)]
mod tests {
    use zeabur_catalog_format::api::ChartCrds;

    use super::*;
    use crate::inputs::input_secrets;
    use crate::install::fixture::{SUC, manifests, snapshot};

    static NO_LABELS: BTreeMap<String, String> = BTreeMap::new();

    fn kind(object: &DynamicObject) -> &str {
        object.types.as_ref().map_or("", |t| t.kind.as_str())
    }

    /// The steps of `file` alone, with no settings, contributions or steps of the caller.
    fn alone(file: &ComponentFile, manifests: &Manifests) -> Result<Vec<Step>, Refusal> {
        steps_of(
            file,
            "0.7.0",
            manifests,
            &Resolved::default(),
            &Contributions::default(),
            &NO_LABELS,
            &[],
        )
    }

    #[test]
    fn a_removal_writes_no_secrets() {
        let velero = &snapshot().components["velero"];
        let steps = alone(velero, &Manifests::new()).unwrap();
        assert!(
            steps
                .iter()
                .flat_map(|s| &s.objects)
                .all(|d| kind(&d.object) != "Secret")
        );
        assert_eq!(
            input_secrets(velero),
            [
                "velero/velero-credentials",
                "velero/velero-ca",
                "velero/velero-repo-credentials",
                "velero/velero-backup-key",
            ]
        );
    }

    /// Given a Helm release whose chart installs CRDs from `crds/`, when its steps are planned,
    /// then the step writes each CRD of its file as Zeabur before the `HelmChart`, a file that
    /// was not downloaded is refused, and a chart without a file writes none.
    #[test]
    fn a_helm_release_writes_the_crds_of_its_chart_before_the_chart() {
        let crd = |name: &str| {
            format!(
                "apiVersion: apiextensions.k8s.io/v1\nkind: CustomResourceDefinition\n\
                 metadata:\n  name: {name}.example.com\nspec:\n  group: example.com\n"
            )
        };
        let url = "https://api.invalid/v3/crds/a.yaml";
        let manifests: Manifests = [(
            url.to_owned(),
            Arc::from(format!("{}---\n{}", crd("as"), crd("bs"))),
        )]
        .into();
        let mut velero = snapshot().components["velero"].clone();
        velero.crds = vec![ChartCrds {
            release: "velero".to_owned(),
            url: url.to_owned(),
            sha256: "0".repeat(64),
        }];
        let step = |file: &ComponentFile, manifests: &Manifests| {
            alone(file, manifests)
                .unwrap()
                .into_iter()
                .find(|s| s.release == "velero")
                .unwrap()
        };
        let step_of = step(&velero, &manifests);
        let kinds: Vec<&str> = step_of.objects.iter().map(|d| kind(&d.object)).collect();
        let chart = kinds.iter().position(|k| *k == "HelmChart").unwrap();
        let crds: Vec<usize> = (0..kinds.len())
            .filter(|i| kinds[*i] == "CustomResourceDefinition")
            .collect();
        assert_eq!(crds.len(), 2);
        assert!(crds.iter().all(|i| *i < chart));
        assert!(
            step_of
                .objects
                .iter()
                .filter(|d| kind(&d.object) == "CustomResourceDefinition")
                .all(|d| d.field_manager == FIELD_MANAGER)
        );
        assert!(alone(&velero, &Manifests::new()).is_err());
        assert_eq!(downloads(&velero).unwrap().last().unwrap().url, url);

        velero.crds.clear();
        assert!(
            step(&velero, &Manifests::new())
                .objects
                .iter()
                .all(|d| kind(&d.object) != "CustomResourceDefinition")
        );
    }

    #[test]
    fn a_namespace_kubernetes_keeps_is_not_written() {
        let traefik = &snapshot().components["traefik"];
        let namespaces: Vec<String> = alone(traefik, &manifests())
            .unwrap()
            .into_iter()
            .flat_map(|s| s.objects)
            .filter(|d| kind(&d.object) == "Namespace")
            .filter_map(|d| d.object.metadata.name)
            .collect();
        assert_eq!(namespaces, ["traefik"]);
    }

    #[test]
    fn a_manifest_release_without_its_files_is_refused() {
        let file = &snapshot().components["system-upgrade-controller"];
        let refusal = alone(file, &Manifests::new()).unwrap_err();
        assert_eq!(
            refusal,
            Refusal::Broken {
                component: "system-upgrade-controller".to_owned(),
                message: format!("{SUC}/crd.yaml was not downloaded"),
            }
        );
    }

    #[test]
    fn each_file_of_a_manifest_release_has_the_catalogs_digest() {
        let snapshot = snapshot();
        let file = &snapshot.components["system-upgrade-controller"];
        assert_eq!(
            downloads(file).unwrap(),
            [
                Download {
                    url: format!("{SUC}/crd.yaml"),
                    sha256: "1393ba034e7691273fc519b721a7f72a0cdbef8c7b051c9e408be96090b8478d"
                        .to_owned(),
                },
                Download {
                    url: format!("{SUC}/system-upgrade-controller.yaml"),
                    sha256: "5b46172058b198f8297c9966aacdcd9da2604f740254f0beae74e61b1ad84eac"
                        .to_owned(),
                },
            ]
        );

        let mut unlisted = file.clone();
        if let Release::Manifest(release) = &mut unlisted.declaration.releases[1] {
            release.url_digests.clear();
        }
        assert_eq!(
            downloads(&unlisted).unwrap_err(),
            Refusal::Broken {
                component: "system-upgrade-controller".to_owned(),
                message: format!(
                    "it lists no sha256 digest for {SUC}/system-upgrade-controller.yaml"
                ),
            }
        );
    }

    #[test]
    fn a_download_is_used_only_when_its_digest_matches() {
        let empty = Download {
            url: "https://example.com/empty.yaml".to_owned(),
            sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_owned(),
        };
        assert_eq!(verify(&empty, Vec::new()).unwrap(), "");
        let changed = verify(&empty, b"kind: Namespace".to_vec()).unwrap_err();
        assert_eq!(
            changed,
            "https://example.com/empty.yaml has sha256 \
             e7b550ce665ab759b7403f5d123fa9fac868093183deb08f77e4eeee9692f3c0, and Zeabur Catalog \
             lists e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        // A file with the listed digest that is no text.
        let binary = Download {
            url: "https://example.com/binary".to_owned(),
            sha256: "a8100ae6aa1940d0b663bb31cd466142ebbdbd5187131b92d93818987832eb89".to_owned(),
        };
        assert_eq!(
            verify(&binary, vec![0xFF]).unwrap_err(),
            "https://example.com/binary is not UTF-8 text"
        );
    }
}
