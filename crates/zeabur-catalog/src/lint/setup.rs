//! The setup Job of `template.yaml` and the objects that wait for it are in the render, and the
//! Job does not wait for itself or for an object it needs.

use std::collections::BTreeMap;

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::{Container, PodSpec, Service};
use serde::Deserialize;
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
use serde_json::Value;
use zeabur_catalog_engine::{pod_security, setup};
use zeabur_catalog_format::problem::LintRule;
use zeabur_catalog_format::template::ObjectRef;

use super::{Found, Subject};

/// Adds what `docs` break of the rules for `setup` of `template.yaml`.
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
pub(super) fn check(subject: &Subject<'_>, docs: &[Value], found: &mut Found) {
    let Some(setup) = &subject.template.setup else {
        return;
    };
    let job_ref = ObjectRef {
        api_version: "batch/v1".to_owned(),
        kind: "Job".to_owned(),
        name: setup.job.clone(),
    };
    let job = docs.iter().find(|doc| setup::names(&job_ref, doc));
    if job.is_none() {
        let job = setup.job.clone();
        found.push("setup.job", LintRule::SetupJobMissing { job });
    }
    let needs = job.map_or_else(Vec::new, |job| needs(job, docs));
    for gate in &setup.gates {
        let name = format!("{}/{}", gate.kind, gate.name);
        if *gate == job_ref {
            found.push("setup.gates", LintRule::SetupJobGated);
        } else if !docs.iter().any(|doc| setup::names(gate, doc)) {
            found.push("setup.gates", LintRule::GateMissing { gate: name });
        } else if needs.iter().any(|need| need == gate) {
            found.push("setup.gates", LintRule::GateNeededBySetup { gate: name });
        }
    }
}

/// The objects of `docs` that `job` needs before its pod can run and reach what it sets up: the
/// `ConfigMap` objects, Secrets, `PersistentVolumeClaim` objects and `ServiceAccount` its pod
/// names, each Service whose name its containers use as a host, and the Deployments and
/// `StatefulSet` objects whose pods those Services select.
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
fn needs(job: &Value, docs: &[Value]) -> Vec<ObjectRef> {
    let spec = Job::deserialize(job)
        .ok()
        .and_then(|job| job.spec)
        .and_then(|spec| spec.template.spec)
        .unwrap_or_default();
    let core = |kind: &str, name: &str| ObjectRef {
        api_version: "v1".to_owned(),
        kind: kind.to_owned(),
        name: name.to_owned(),
    };
    let mut needs: Vec<ObjectRef> = pod_objects(&spec)
        .into_iter()
        .map(|(kind, name)| core(kind, &name))
        .collect();
    let texts: Vec<&str> = spec
        .containers
        .iter()
        .chain(spec.init_containers.iter().flatten())
        .flat_map(container_texts)
        .collect();
    for doc in docs {
        let reference = core("Service", &name_of(doc));
        if !setup::names(&reference, doc) || !texts.iter().any(|t| has_host(t, &reference.name)) {
            continue;
        }
        needs.push(reference);
        let selector = Service::deserialize(doc)
            .ok()
            .and_then(|s| s.spec)
            .and_then(|s| s.selector)
            .unwrap_or_default();
        for workload in docs {
            let labels = pod_security::pod_template(workload)
                .ok()
                .flatten()
                .and_then(|t| t.metadata)
                .and_then(|m| m.labels)
                .unwrap_or_default();
            if !selector.is_empty() && selected(&selector, &labels) {
                let head = Head::deserialize(workload).unwrap_or_default();
                needs.push(ObjectRef {
                    api_version: head.api_version,
                    kind: head.kind,
                    name: head.metadata.name,
                });
            }
        }
    }
    needs
}

/// The objects of the namespace that a pod with `spec` names, by kind and name.
fn pod_objects(spec: &PodSpec) -> Vec<(&'static str, String)> {
    let mut objects = Vec::new();
    if let Some(account) = &spec.service_account_name {
        objects.push(("ServiceAccount", account.clone()));
    }
    for volume in spec.volumes.iter().flatten() {
        if let Some(c) = &volume.config_map {
            objects.push(("ConfigMap", c.name.clone()));
        }
        if let Some(s) = volume.secret.as_ref().and_then(|s| s.secret_name.clone()) {
            objects.push(("Secret", s));
        }
        if let Some(c) = &volume.persistent_volume_claim {
            objects.push(("PersistentVolumeClaim", c.claim_name.clone()));
        }
        for source in volume
            .projected
            .iter()
            .flat_map(|p| p.sources.iter().flatten())
        {
            if let Some(c) = &source.config_map {
                objects.push(("ConfigMap", c.name.clone()));
            }
            if let Some(s) = &source.secret {
                objects.push(("Secret", s.name.clone()));
            }
        }
    }
    let containers = spec
        .containers
        .iter()
        .chain(spec.init_containers.iter().flatten());
    for container in containers {
        for from in container.env_from.iter().flatten() {
            if let Some(c) = &from.config_map_ref {
                objects.push(("ConfigMap", c.name.clone()));
            }
            if let Some(s) = &from.secret_ref {
                objects.push(("Secret", s.name.clone()));
            }
        }
        for env in container.env.iter().flatten() {
            let from = env.value_from.as_ref();
            if let Some(c) = from.and_then(|f| f.config_map_key_ref.as_ref()) {
                objects.push(("ConfigMap", c.name.clone()));
            }
            if let Some(s) = from.and_then(|f| f.secret_key_ref.as_ref()) {
                objects.push(("Secret", s.name.clone()));
            }
        }
    }
    objects
}

/// The command, arguments and environment values of `container`.
fn container_texts(container: &Container) -> Vec<&str> {
    container
        .command
        .iter()
        .flatten()
        .chain(container.args.iter().flatten())
        .map(String::as_str)
        .chain(
            container
                .env
                .iter()
                .flatten()
                .filter_map(|e| e.value.as_deref()),
        )
        .collect()
}

/// Whether `text` has `name` as a host: not inside a longer name or after a dot.
fn has_host(text: &str, name: &str) -> bool {
    let inner = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    text.match_indices(name).any(|(i, _)| {
        let before = text.get(..i).and_then(|t| t.chars().next_back());
        let after = text.get(i + name.len()..).and_then(|t| t.chars().next());
        !before.is_some_and(|c| inner(c) || c == '.') && !after.is_some_and(inner)
    })
}

/// Whether `labels` has every label of `selector`.
fn selected(selector: &BTreeMap<String, String>, labels: &BTreeMap<String, String>) -> bool {
    selector.iter().all(|(k, v)| labels.get(k) == Some(v))
}

/// The `metadata.name` of `doc`.
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
fn name_of(doc: &Value) -> String {
    Head::deserialize(doc).unwrap_or_default().metadata.name
}

/// The fields that name an object.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head {
    #[serde(default)]
    api_version: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    metadata: Name,
}

#[derive(Debug, Default, Deserialize)]
struct Name {
    #[serde(default)]
    name: String,
}

#[cfg(test)]
mod tests {
    use zeabur_catalog_format::problem::LintRule;
    use zeabur_catalog_format::template::Template;

    use super::super::Found;
    use super::super::tests::{docs, subject, template};

    /// A Job that signs up the administrator at the Service `app`, with the Secret `admin`.
    const JOB: &str = "apiVersion: batch/v1
kind: Job
metadata: {name: setup}
spec:
  template:
    spec:
      containers:
        - name: setup
          image: example.test/setup
          args: ['curl', '-d', '@-', 'http://app:8080/api/signup']
          env:
            - name: PASSWORD
              valueFrom: {secretKeyRef: {name: admin, key: password}}
---
apiVersion: v1
kind: Secret
metadata: {name: admin}
---
apiVersion: v1
kind: Service
metadata: {name: app}
spec: {selector: {app: app}, ports: [{name: http, port: 8080}]}
---
apiVersion: apps/v1
kind: Deployment
metadata: {name: app}
spec:
  template:
    metadata: {labels: {app: app}}
    spec: {containers: [{name: app, image: example.test/app}]}
---
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata: {name: app}
";

    /// The template whose setup Job is `job` and whose gates are `gates`, as
    /// `(apiVersion, kind, name)`.
    fn gated(job: &str, gates: &[(&str, &str, &str)]) -> Template {
        let mut template = template(&[], &[]);
        let gates: Vec<String> = gates
            .iter()
            .map(|(a, k, n)| format!("{{apiVersion: {a}, kind: {k}, name: {n}}}"))
            .collect();
        template.setup = Some(
            serde_saphyr::from_str(&format!("{{job: {job}, gates: [{}]}}", gates.join(", ")))
                .unwrap(),
        );
        template
    }

    fn rules(template: &Template) -> Vec<LintRule> {
        let mut found = Found::default();
        super::check(&subject(template), &docs(JOB), &mut found);
        found.0.into_iter().map(|p| p.rule).collect()
    }

    #[test]
    fn a_setup_gates_objects_of_the_render_that_its_job_does_not_need() {
        let ingress = ("networking.k8s.io/v1", "Ingress", "app");
        assert_eq!(rules(&gated("setup", &[ingress])), []);
        assert_eq!(
            rules(&gated("missing", &[ingress])),
            [LintRule::SetupJobMissing {
                job: "missing".to_owned()
            }]
        );
        assert_eq!(
            rules(&gated(
                "setup",
                &[("networking.k8s.io/v1", "Ingress", "web")]
            )),
            [LintRule::GateMissing {
                gate: "Ingress/web".to_owned()
            }]
        );
        assert_eq!(
            rules(&gated("setup", &[("batch/v1", "Job", "setup")])),
            [LintRule::SetupJobGated]
        );
        for (kind, api) in [
            ("Secret", "v1"),
            ("Service", "v1"),
            ("Deployment", "apps/v1"),
        ] {
            let name = if kind == "Secret" { "admin" } else { "app" };
            assert_eq!(
                rules(&gated("setup", &[(api, kind, name)])),
                [LintRule::GateNeededBySetup {
                    gate: format!("{kind}/{name}")
                }],
                "{kind}"
            );
        }
    }

    #[test]
    fn a_host_is_a_whole_name() {
        assert!(super::has_host("http://app:8080/", "app"));
        assert!(super::has_host("host: 'app', port: 80", "app"));
        assert!(!super::has_host("http://app-db:5432/", "app"));
        assert!(!super::has_host("http://web.app/", "app"));
        assert!(!super::has_host("http://myapp/", "app"));
    }
}
