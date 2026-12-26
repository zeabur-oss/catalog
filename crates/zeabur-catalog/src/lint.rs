//! The template lint: the rules for the objects a template renders into. They stay in the
//! template's namespace, run pinned images with bounded resources at the Pod Security level of
//! their service, reach only the pods and networks they declare, and read as the services that
//! `templates/<id>.json` publishes.
//!
//! The objects of an operator are custom resources, which the lint reads as the operator's
//! fields it knows. A field of another shape reads as empty, so a rule that needs it fails.

mod operators;
mod safety;
mod services;
mod view;

use std::collections::{BTreeMap, BTreeSet};

#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
use serde_json::Value;
use zeabur_catalog_format::problem::{LintProblem, LintRule};
use zeabur_catalog_format::template::Template;
use zeabur_catalog_format::{Catalog, order};

/// Repository-only checks in config/lint.yaml.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Config {
    pub(crate) unpinned_images: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    pub(crate) templates: BTreeMap<String, Services>,
}

#[derive(Debug, Default, Clone, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Services {
    pub(crate) baseline: Vec<String>,
    pub(crate) unauthenticated: Vec<String>,
}

impl Config {
    pub(crate) fn read(root: &std::path::Path, catalog: &Catalog) -> Result<Self, String> {
        let config: Self = crate::policy::read_yaml(root, "config/lint.yaml")?;
        for (id, services) in &config.templates {
            for names in [&services.baseline, &services.unauthenticated] {
                let mut seen = BTreeSet::new();
                for name in names {
                    if !seen.insert(name) {
                        return Err(format!("config/lint.yaml: repeated service {id}/{name}"));
                    }
                }
            }
            if !catalog.templates.contains_key(id) {
                return Err(format!("config/lint.yaml: unknown template {id}"));
            }
        }
        for (id, releases) in &config.unpinned_images {
            for name in releases.keys() {
                if catalog
                    .components
                    .get(id)
                    .and_then(|c| c.release(name))
                    .and_then(|r| r.helm())
                    .is_none()
                {
                    return Err(format!(
                        "config/lint.yaml: unknown Helm release {id}/{name}"
                    ));
                }
            }
        }
        Ok(config)
    }
}

/// What the lint checks: a template, rendered into a namespace.
#[derive(Debug, Clone)]
pub(crate) struct Subject<'a> {
    /// The template ID.
    pub(crate) id: &'a str,
    /// `template.yaml`.
    pub(crate) template: &'a Template,
    pub(crate) services: Services,
    pub(crate) providers: Vec<String>,
    /// The namespace the objects are rendered for.
    pub(crate) namespace: &'a str,
}

impl<'a> Subject<'a> {
    pub(crate) fn new(
        catalog: &Catalog,
        id: &'a str,
        template: &'a Template,
        namespace: &'a str,
        services: Services,
    ) -> Result<Self, String> {
        let providers = template
            .requires
            .iter()
            .map(|r| order::provider(&catalog.components, r, id).map(str::to_owned))
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            id,
            template,
            services,
            providers,
            namespace,
        })
    }

    /// Whether the template requires `id` directly or by capability.
    fn requires(&self, id: &str) -> bool {
        self.providers.iter().any(|p| p == id)
    }

    /// Whether `security.risks` lists a risk.
    const fn has_risks(&self) -> bool {
        !self.template.security.risks.is_empty()
    }
}

/// The problems the lint finds in `docs`, the objects `subject` renders into.
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
pub(crate) fn lint(subject: &Subject<'_>, docs: &[Value]) -> Vec<LintProblem> {
    let mut found = Found::default();
    let derived = zeabur_catalog_engine::services::derive(docs);
    safety::check(subject, &derived.services, docs, &mut found);
    services::check(&derived, &mut found);
    found.0
}

/// The problems found so far, in order.
#[derive(Debug, Default)]
struct Found(Vec<LintProblem>);

impl Found {
    /// Adds `rule`, broken at `at`.
    fn push(&mut self, at: &str, rule: LintRule) {
        self.0.push(LintProblem {
            at: at.to_owned(),
            rule,
        });
    }
}

#[cfg(test)]
mod tests {

    #[expect(
        clippy::disallowed_types,
        reason = "a template renders objects of any kind"
    )]
    use serde_json::Value;
    use zeabur_catalog_format::common::Reference;
    use zeabur_catalog_format::problem::LintRule;
    use zeabur_catalog_format::template::Template;

    use super::{Found, Subject};

    /// A Deployment that breaks no rule for the template `app`.
    pub(super) const SAFE: &str = "apiVersion: apps/v1
kind: Deployment
metadata:
  name: app
  annotations:
    org.opencontainers.image.documentation: https://example.test/app/
spec:
  template:
    metadata:
      labels: {app: app, templates.zeabur.com/template: app}
    spec:
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: app
          image: example.test/app@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
          securityContext:
            allowPrivilegeEscalation: false
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 10m, memory: 16Mi}
            limits: {cpu: 100m, memory: 32Mi}
          readinessProbe: {tcpSocket: {port: 8080}}
          livenessProbe: {tcpSocket: {port: 8080}}
";

    /// `text` with the first `from` replaced; panics when `text` has no `from`.
    pub(super) fn replace(text: &str, from: &str, to: &str) -> String {
        assert!(text.contains(from), "{text} has no {from}");
        text.replacen(from, to, 1)
    }

    /// `@sha256:` and a digest.
    pub(super) fn digest() -> String {
        format!("@sha256:{}", "a".repeat(64))
    }

    /// A NetworkPolicy that allows ingress to the template's pods from `peer`.
    pub(super) fn allow(peer: &str) -> String {
        format!(
            "---\napiVersion: networking.k8s.io/v1\nkind: NetworkPolicy\nmetadata: {{name: allow}}\n\
             spec:\n  podSelector: {{matchLabels: {{templates.zeabur.com/template: app}}}}\n  \
             policyTypes: [Ingress]\n  ingress: [{{from: [{peer}]}}]\n"
        )
    }

    /// A template with the given requirements.
    pub(super) fn template(requires: &[&str]) -> Template {
        let mut template: Template = serde_saphyr::from_str(
            "apiVersion: catalog.zeabur.com/v4
kind: Template
metadata:
  name: App
  summary: An app.
  locales: {}
  license: MIT
  homepage: https://example.test
  docs: https://example.test
  version: '1'
security: {summary: An app., risks: []}
",
        )
        .unwrap();
        template.requires = requires
            .iter()
            .map(|id| Reference::Component((*id).to_owned()))
            .collect();
        template
    }

    /// Adds a risk to `security.risks`.
    pub(super) fn with_risk(mut template: Template) -> Template {
        template.security.risks = serde_saphyr::from_str(
            "[{risk: Operator generated pods, mitigation: Pinned catalog review, locales: {}}]",
        )
        .unwrap();
        template
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a template renders objects of any kind"
    )]
    pub(super) fn docs(manifest: &str) -> Vec<Value> {
        crate::render::documents(manifest.as_bytes()).unwrap()
    }

    /// The template `app` in the namespace `test`.
    pub(super) fn subject(template: &Template) -> Subject<'_> {
        Subject {
            id: "app",
            template,
            services: super::Services::default(),
            providers: template
                .requires
                .iter()
                .filter_map(|r| match r {
                    Reference::Component(id) => Some(id.clone()),
                    Reference::Capability(_) => None,
                })
                .collect(),
            namespace: "test",
        }
    }

    /// The rules the objects of `manifest` break of the rules for every object, the operator
    /// rules included.
    pub(super) fn safety(template: &Template, manifest: &str) -> Vec<LintRule> {
        configured(&subject(template), manifest)
    }

    pub(super) fn configured(subject: &Subject<'_>, manifest: &str) -> Vec<LintRule> {
        let mut found = Found::default();
        let docs = docs(manifest);
        let services = zeabur_catalog_engine::services::derive(&docs).services;
        super::safety::check(subject, &services, &docs, &mut found);
        found.0.into_iter().map(|p| p.rule).collect()
    }

    /// Asserts that `rules` has a rule that matches the pattern.
    macro_rules! assert_breaks {
        ($rules:expr, $pattern:pat $(if $guard:expr)?) => {{
            let rules = &$rules;
            assert!(
                rules.iter().any(|r| matches!(r, $pattern $(if $guard)?)),
                "{rules:?} has no {}",
                stringify!($pattern)
            );
        }};
    }
    pub(super) use assert_breaks;
}
