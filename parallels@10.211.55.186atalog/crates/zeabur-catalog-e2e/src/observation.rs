//! Records the inputs and result of a full trial.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use k8s_openapi::api::core::v1::{Node, PodSpec};
use kube::Api;
use kube::api::ListParams;
#[expect(
    clippy::disallowed_types,
    reason = "operator resources can put image fields anywhere"
)]
use serde_json::Value;
use zeabur_catalog_engine::snapshot::{Snapshot, TemplateFile};
use zeabur_catalog_engine::template::{self, Options};
use zeabur_catalog_format::api::{
    Environment, MeasuredVersion, MeasurementFile, PodUsage, RunResult,
};
use zeabur_catalog_format::component::Release;
use zeabur_catalog_kube::KubeCluster;

use crate::measurements::{self, Pins, Profile};
use crate::{Result, Subject, components};

pub(crate) struct Observation {
    dir: Option<PathBuf>,
    environment: Environment,
    pub(crate) pods: Vec<PodUsage>,
    pub(crate) versions: Vec<MeasuredVersion>,
}

impl Observation {
    /// Takes the identity from the cluster and the digests from the API installed by the trial.
    pub(crate) async fn start(
        subject: Subject<'_>,
        snapshot: &Snapshot,
        cluster: &KubeCluster,
        order: &[String],
    ) -> Result<Option<Self>> {
        let dir = std::env::var_os("ZEABUR_CATALOG_OBSERVATIONS").map(PathBuf::from);
        let distribution = match std::env::var("ZEABUR_CATALOG_DISTRIBUTION") {
            Ok(distribution) => distribution,
            Err(std::env::VarError::NotPresent) if dir.is_none() => return Ok(None),
            Err(std::env::VarError::NotPresent) => "kind".to_owned(),
            Err(error) => return Err(error.into()),
        };
        let client = cluster.client();
        let nodes = Api::<Node>::all(client.clone())
            .list(&ListParams::default())
            .await?
            .items;
        let profile = Profile::ALL
            .into_iter()
            .find(|p| p.name() == distribution && usize::try_from(p.nodes) == Ok(nodes.len()))
            .ok_or_else(|| {
                format!(
                    "unsupported full-tier profile: {distribution} with {} nodes",
                    nodes.len()
                )
            })?;
        let version = client.apiserver_version().await?;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut environment = Pins::read(&root)?.environment(profile, "");
        measurements::server(&mut environment, &version.git_version, &version.platform)?;
        let (id, digest, versions) = match subject {
            Subject::Component(id) => {
                let component = snapshot
                    .components
                    .get(id)
                    .ok_or("missing measured component")?;
                if !profile.component(&component.declaration) {
                    return Err(format!("{id} is outside the {} profile", profile.name()).into());
                }
                if !components::measurable(id) {
                    return Ok(None);
                }
                (
                    id,
                    &component.source_digest,
                    component
                        .declaration
                        .releases
                        .iter()
                        .filter_map(release_version)
                        .collect(),
                )
            }
            Subject::Template(id) => {
                if !profile.templates(&environment.platform.architecture) {
                    return Err("full-tier templates require one kind node on amd64".into());
                }
                let template = snapshot
                    .templates
                    .get(id)
                    .ok_or("missing measured template")?;
                (id, &template.source_digest, Vec::new())
            }
        };
        environment.source_digest = Some(digest.clone());
        environment.dependencies = order
            .iter()
            .filter(|dep| !matches!(subject, Subject::Component(_) if *dep == id))
            .map(|dep| {
                let file = snapshot
                    .components
                    .get(dep)
                    .ok_or_else(|| format!("missing dependency {dep}"))?;
                Ok((dep.clone(), file.source_digest.clone()))
            })
            .collect::<Result<_>>()?;
        environment.measured_on = time::OffsetDateTime::now_utc().date().to_string();
        Ok(Some(Self {
            dir,
            environment,
            pods: Vec::new(),
            versions,
        }))
    }

    /// Writes one observed environment after cleanup decides the result.
    pub(crate) fn finish(mut self, subject: Subject<'_>, passed: bool) -> Result {
        let Some(dir) = self.dir else { return Ok(()) };
        let (component, template, name) = match subject {
            Subject::Component(id) => (Some(id.to_owned()), None, format!("component-{id}")),
            Subject::Template(id) if passed => {
                (None, Some(id.to_owned()), format!("template-{id}"))
            }
            Subject::Template(_) => return Ok(()),
        };
        self.environment.result = if passed {
            RunResult::Passed
        } else {
            RunResult::Failed
        };
        if passed {
            self.environment.pods = self.pods;
        }
        self.environment.versions = self.versions;
        let file = MeasurementFile {
            component,
            template,
            environments: vec![self.environment],
        };
        measurements::write(&dir.join(format!("{name}.json")), &file)
    }
}

fn release_version(release: &Release) -> Option<MeasuredVersion> {
    let (name, version) = match release {
        Release::Helm(r) => (&r.name, &r.version),
        Release::Manifest(r) => (&r.name, &r.version),
        Release::Inline(_) | Release::Unknown => return None,
    };
    (!version.is_empty()).then(|| MeasuredVersion {
        release: Some(name.clone()),
        image: None,
        version: Some(version.clone()),
        digest: None,
    })
}

/// Captures images from the rendered workload specs, including operator inputs.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the renderer returns both built-in and arbitrary operator resources"
)]
pub(crate) fn template_versions(
    id: &str,
    file: &TemplateFile,
    options: &Options<'_>,
) -> Result<Vec<MeasuredVersion>> {
    let objects = template::render(id, &file.template, &file.manifests, options)?;
    let mut images = BTreeSet::new();
    for object in &objects {
        let path = match object.get("kind").and_then(Value::as_str) {
            Some("Pod") => "/spec",
            Some("Deployment" | "DaemonSet" | "StatefulSet" | "ReplicaSet" | "Job") => {
                "/spec/template/spec"
            }
            Some("CronJob") => "/spec/jobTemplate/spec/template/spec",
            _ => "",
        };
        if let Some(spec) = (!path.is_empty()).then(|| object.pointer(path)).flatten() {
            let spec: PodSpec = serde_json::from_value(spec.clone())?;
            images.extend(
                spec.containers
                    .into_iter()
                    .chain(spec.init_containers.into_iter().flatten())
                    .filter_map(|container| container.image),
            );
            images.extend(
                spec.ephemeral_containers
                    .into_iter()
                    .flatten()
                    .filter_map(|container| container.image),
            );
        } else {
            custom_images(object, &mut images);
        }
    }
    Ok(images
        .iter()
        .filter(|image| !image.is_empty() && !image.contains("{{"))
        .map(|image| image_version(image))
        .collect())
}

/// Operator CRDs have no common schema for their image fields.
#[expect(
    clippy::disallowed_types,
    reason = "operator resources can put image fields anywhere"
)]
fn custom_images(value: &Value, images: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                if name == "image"
                    && let Value::String(image) = value
                {
                    images.insert(image.clone());
                }
                custom_images(value, images);
            }
        }
        Value::Array(values) => {
            for value in values {
                custom_images(value, images);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn image_version(reference: &str) -> MeasuredVersion {
    let (name, digest) = reference
        .split_once('@')
        .map_or((reference, None), |(name, digest)| {
            (name, Some(digest.to_owned()))
        });
    let (image, version) = name
        .rsplit_once(':')
        .filter(|(_, tag)| !tag.contains('/'))
        .map_or((name, None), |(image, tag)| (image, Some(tag.to_owned())));
    MeasuredVersion {
        release: None,
        image: Some(image.to_owned()),
        version,
        digest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_versions_keep_registry_ports_and_digests() {
        let image = image_version("registry:5000/app:1.2@sha256:abc");
        assert_eq!(image.image.as_deref(), Some("registry:5000/app"));
        assert_eq!(image.version.as_deref(), Some("1.2"));
        assert_eq!(image.digest.as_deref(), Some("sha256:abc"));
        let image = image_version("registry:5000/app@sha256:abc");
        assert_eq!(image.image.as_deref(), Some("registry:5000/app"));
        assert_eq!(image.version, None);
        assert_eq!(image.digest.as_deref(), Some("sha256:abc"));
    }
}
