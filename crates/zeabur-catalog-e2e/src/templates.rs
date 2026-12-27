//! Test inputs and check registration for templates.

use std::collections::{BTreeMap, BTreeSet};

use kube::api::DynamicObject;
use zeabur_catalog_format::common::Reference;
use zeabur_catalog_format::component::Component;
use zeabur_catalog_format::input::{Input, InputValue};
use zeabur_catalog_format::order::{self, OrderError};

use crate::{Check, Result, S3};

/// The issuer used when a test template requests a certificate.
pub const CLUSTER_ISSUER: &str = "ci-selfsigned";

/// Input values shared by every template that declares them.
const INPUTS: [(&str, &str); 3] = [
    ("adminEmail", "admin@example.test"),
    ("ownerEmail", "owner@example.test"),
    ("providerSecret", "e2e-provider"),
];

/// The test data for a template.
#[derive(Debug)]
pub struct TemplateTest {
    /// Input values specific to the template.
    pub(crate) inputs: BTreeMap<String, String>,
    /// Objects to apply before the template.
    pub(crate) setup: Option<fn() -> Result<Vec<DynamicObject>>>,
    /// The template needs the HTTPS object store.
    pub(crate) s3: bool,
    /// Seconds to wait for the template objects.
    pub(crate) timeout: u64,
    /// The functional check after the template is current.
    pub(crate) check: Option<Check>,
}

impl Default for TemplateTest {
    fn default() -> Self {
        Self {
            inputs: BTreeMap::new(),
            setup: None,
            s3: false,
            timeout: 900,
            check: None,
        }
    }
}

impl TemplateTest {
    /// The test inputs, including shared values for inputs the template declares.
    ///
    /// # Errors
    ///
    /// A test value does not fit the input's schema.
    pub fn inputs(
        &self,
        declared: &[Input],
        domain: &str,
        issuer: Option<&str>,
    ) -> std::result::Result<BTreeMap<String, InputValue>, String> {
        let shared = [("domain", Some(domain)), ("clusterIssuer", issuer)];
        declared
            .iter()
            .filter_map(|input| {
                let name = input.name.as_str();
                let text = self.inputs.get(name).map(String::as_str).or_else(|| {
                    INPUTS
                        .iter()
                        .map(|&(key, value)| (key, Some(value)))
                        .chain(shared)
                        .find_map(|(key, value)| (key == name).then_some(value).flatten())
                })?;
                Some(
                    input
                        .schema
                        .parse(text)
                        .map(|value| (input.name.clone(), value))
                        .map_err(|problem| format!("{name}: {problem}")),
                )
            })
            .collect()
    }

    /// Objects to apply before the template, as a YAML stream.
    ///
    /// # Errors
    ///
    /// A test object cannot be decoded or encoded.
    pub fn setup_yaml(&self) -> std::result::Result<String, String> {
        let Some(setup) = self.setup else {
            return Ok(String::new());
        };
        setup()
            .map_err(|e| e.to_string())?
            .iter()
            .try_fold(String::new(), |mut yaml, object| {
                yaml.push_str("---\n");
                yaml.push_str(&serde_json::to_string(object).map_err(|e| e.to_string())?);
                yaml.push('\n');
                Ok(yaml)
            })
    }
}

/// Components the template test installs, in dependency order.
///
/// # Errors
///
/// A required component is unknown or there is a dependency cycle.
pub fn install_order<C: AsRef<Component>>(
    components: &BTreeMap<String, C>,
    id: &str,
    requires: &[Reference],
) -> std::result::Result<Vec<String>, OrderError> {
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();
    for reference in requires {
        let provider = order::provider(components, reference, id)?;
        for component in order::install_order(components, provider)?
            .into_iter()
            .flatten()
        {
            if seen.insert(component.clone()) {
                ordered.push(component);
            }
        }
    }
    Ok(ordered)
}

mod anythingllm;
mod browserless;
mod caddy;
mod clickhouse;
mod cliproxyapi;
mod coai;
#[path = "templates/code-server.rs"]
mod code_server;
mod crawl4ai;
mod dify;
mod dragonfly;
#[path = "templates/error-pages.rs"]
mod error_pages;
mod excalidraw;
mod ghost;
mod gitea;
mod glitchtip;
mod gost;
mod gotenberg;
mod grafana;
mod halo;
mod hedgedoc;
#[path = "templates/hermes-agent.rs"]
mod hermes_agent;
mod keycloak;
mod langbot;
mod langfuse;
mod librechat;
mod listmonk;
mod litellm;
mod lobechat;
mod loki;
mod mailpit;
mod mariadb;
mod mattermost;
mod meilisearch;
mod memos;
mod metabase;
mod miniflux;
mod mongodb;
mod mysql;
mod n8n;
#[path = "templates/n8n-ai-brain.rs"]
mod n8n_ai_brain;
#[path = "templates/n8n-queue.rs"]
mod n8n_queue;
#[path = "templates/new-api.rs"]
mod new_api;
mod nginx;
mod ntfy;
mod ollama;
#[path = "templates/open-webui.rs"]
mod open_webui;
mod openclaw;
mod openlist;
#[path = "templates/opentelemetry-collector.rs"]
mod opentelemetry_collector;
#[path = "templates/paperless-ngx.rs"]
mod paperless_ngx;
mod pgadmin;
mod phpmyadmin;
mod postgresql;
#[path = "templates/postgresql-pgvector.rs"]
mod postgresql_pgvector;
mod prometheus;
mod qdrant;
mod rabbitmq;
mod rsshub;
mod searxng;
mod seaweedfs;
mod sillytavern;
mod simplehub;
mod supabase;
mod tempo;
mod temporal;
mod umami;
mod unleash;
#[path = "templates/uptime-kuma.rs"]
mod uptime_kuma;
mod vaultwarden;
mod verdaccio;
mod victorialogs;
mod victoriametrics;
mod victoriatraces;
mod wordpress;

/// The template test, with default behavior for subjects without a fixture.
#[must_use]
pub fn test(id: &str, store: &S3) -> TemplateTest {
    match id {
        "anythingllm" => anythingllm::test(store),
        "browserless" => browserless::test(store),
        "caddy" => caddy::test(store),
        "clickhouse" => clickhouse::test(store),
        "cliproxyapi" => cliproxyapi::test(store),
        "coai" => coai::test(store),
        "code-server" => code_server::test(store),
        "crawl4ai" => crawl4ai::test(store),
        "dify" => dify::test(store),
        "dragonfly" => dragonfly::test(store),
        "error-pages" => error_pages::test(store),
        "excalidraw" => excalidraw::test(store),
        "ghost" => ghost::test(store),
        "gitea" => gitea::test(store),
        "glitchtip" => glitchtip::test(store),
        "gost" => gost::test(store),
        "gotenberg" => gotenberg::test(store),
        "grafana" => grafana::test(store),
        "halo" => halo::test(store),
        "hedgedoc" => hedgedoc::test(store),
        "hermes-agent" => hermes_agent::test(store),
        "keycloak" => keycloak::test(store),
        "langbot" => langbot::test(store),
        "langfuse" => langfuse::test(store),
        "librechat" => librechat::test(store),
        "listmonk" => listmonk::test(store),
        "litellm" => litellm::test(store),
        "lobechat" => lobechat::test(store),
        "loki" => loki::test(store),
        "mailpit" => mailpit::test(store),
        "mariadb" => mariadb::test(store),
        "mattermost" => mattermost::test(store),
        "meilisearch" => meilisearch::test(store),
        "memos" => memos::test(store),
        "metabase" => metabase::test(store),
        "miniflux" => miniflux::test(store),
        "mongodb" => mongodb::test(store),
        "mysql" => mysql::test(store),
        "n8n" => n8n::test(store),
        "n8n-ai-brain" => n8n_ai_brain::test(store),
        "n8n-queue" => n8n_queue::test(store),
        "new-api" => new_api::test(store),
        "nginx" => nginx::test(store),
        "ntfy" => ntfy::test(store),
        "ollama" => ollama::test(store),
        "open-webui" => open_webui::test(store),
        "openclaw" => openclaw::test(store),
        "openlist" => openlist::test(store),
        "opentelemetry-collector" => opentelemetry_collector::test(store),
        "paperless-ngx" => paperless_ngx::test(store),
        "pgadmin" => pgadmin::test(store),
        "phpmyadmin" => phpmyadmin::test(store),
        "postgresql" => postgresql::test(store),
        "postgresql-pgvector" => postgresql_pgvector::test(store),
        "prometheus" => prometheus::test(store),
        "qdrant" => qdrant::test(store),
        "rabbitmq" => rabbitmq::test(store),
        "rsshub" => rsshub::test(store),
        "searxng" => searxng::test(store),
        "seaweedfs" => seaweedfs::test(store),
        "sillytavern" => sillytavern::test(store),
        "simplehub" => simplehub::test(store),
        "supabase" => supabase::test(store),
        "tempo" => tempo::test(store),
        "temporal" => temporal::test(store),
        "umami" => umami::test(store),
        "unleash" => unleash::test(store),
        "uptime-kuma" => uptime_kuma::test(store),
        "vaultwarden" => vaultwarden::test(store),
        "verdaccio" => verdaccio::test(store),
        "victorialogs" => victorialogs::test(store),
        "victoriametrics" => victoriametrics::test(store),
        "victoriatraces" => victoriatraces::test(store),
        "wordpress" => wordpress::test(store),
        _ => TemplateTest::default(),
    }
}
