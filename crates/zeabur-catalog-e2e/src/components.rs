//! Test values and check registration for components.

use zeabur_catalog_engine::inputs::Settings;
use zeabur_catalog_format::component::HelmRelease;
use zeabur_catalog_format::values::{Values, merge, release_values};

use crate::{Check, S3};

/// When the component needs the HTTPS store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoreUse {
    /// No S3 dependency.
    None,
    /// Helm settings need credentials even when installed for another subject.
    Install,
    /// Only the component's own functional check accesses S3.
    Check,
}

/// The test data for a component.
#[derive(Debug)]
pub(crate) struct ComponentTest {
    /// The person's Helm values and Secret keys.
    pub(crate) settings: Settings,
    /// The component needs the HTTPS object store.
    pub(crate) s3: StoreUse,
    /// A script to run on each node before installation.
    pub(crate) node_setup: Option<&'static str>,
    /// Its health checks can pass with the test inputs.
    pub(crate) health: bool,
    /// The admission level for the namespace that holds the test objects.
    pub(crate) security: &'static str,
    /// The functional check after installation.
    pub(crate) check: Option<Check>,
    /// After `check`, the trial removes the component and installs it again in the same
    /// cluster, checks that the objects `check` applied keep their `uid`, then runs this.
    pub(crate) reinstall: Option<Check>,
}

impl Default for ComponentTest {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            s3: StoreUse::None,
            node_setup: None,
            health: true,
            security: "baseline",
            check: None,
            reinstall: None,
        }
    }
}

/// Merges the fixture's values over a Helm release's values and contributions.
#[must_use]
pub fn release_values_with_test(
    test: &Settings,
    release: &HelmRelease,
    contributed: Values,
) -> Values {
    let mut values = release_values(release, contributed);
    if let Some(test) = test.releases.get(&release.name) {
        merge(&mut values, test.clone());
    }
    values
}

/// The person's layer for a component test, using the given store.
#[must_use]
pub fn settings(id: &str, store: &S3) -> Settings {
    test(id, store).settings
}

#[path = "components/cert-manager.rs"]
mod cert_manager;
#[path = "components/cloudnative-pg.rs"]
mod cloudnative_pg;
mod crowdsec;
#[path = "components/dragonfly-operator.rs"]
mod dragonfly_operator;
#[path = "components/external-secrets.rs"]
mod external_secrets;
mod keda;
mod keel;
#[path = "components/local-path-provisioner.rs"]
mod local_path_provisioner;
mod longhorn;
#[path = "components/mariadb-operator.rs"]
mod mariadb_operator;
#[path = "components/metrics-server.rs"]
mod metrics_server;
mod moco;
#[path = "components/percona-mongodb.rs"]
mod percona_mongodb;
mod reloader;
#[path = "components/request-metrics.rs"]
mod request_metrics;
#[path = "components/seaweedfs-operator.rs"]
mod seaweedfs_operator;
#[path = "components/tailscale-operator.rs"]
mod tailscale_operator;
mod traefik;
#[path = "components/trivy-operator.rs"]
mod trivy_operator;
mod velero;
#[path = "components/victoria-logs.rs"]
mod victoria_logs;
#[path = "components/victoria-metrics.rs"]
mod victoria_metrics;
#[path = "components/zeabur-builder.rs"]
mod zeabur_builder;

/// Whether the test can reach health and produce an idle measurement.
#[must_use]
pub fn measurable(id: &str) -> bool {
    test(id, &S3::placeholder()).health
}

/// The component test, with default behavior for subjects without a fixture.
#[must_use]
pub(crate) fn test(id: &str, store: &S3) -> ComponentTest {
    match id {
        "cert-manager" => cert_manager::test(store),
        "cloudnative-pg" => cloudnative_pg::test(store),
        "crowdsec" => crowdsec::test(store),
        "dragonfly-operator" => dragonfly_operator::test(store),
        "external-secrets" => external_secrets::test(store),
        "k8up" => ComponentTest {
            reinstall: Some(|_| Box::pin(async { Ok(()) })),
            ..ComponentTest::default()
        },
        "keda" => keda::test(store),
        "keel" => keel::test(store),
        "local-path-provisioner" => local_path_provisioner::test(store),
        "longhorn" => longhorn::test(store),
        "mariadb-operator" => mariadb_operator::test(store),
        "metrics-server" => metrics_server::test(store),
        "moco" => moco::test(store),
        "percona-mongodb" => percona_mongodb::test(store),
        "reloader" => reloader::test(store),
        "request-metrics" => request_metrics::test(store),
        "seaweedfs-operator" => seaweedfs_operator::test(store),
        "tailscale-operator" => tailscale_operator::test(store),
        "traefik" => traefik::test(store),
        "trivy-operator" => trivy_operator::test(store),
        "velero" => velero::test(store),
        "victoria-logs" => victoria_logs::test(store),
        "victoria-metrics" => victoria_metrics::test(store),
        "zeabur-builder" => zeabur_builder::test(store),
        _ => ComponentTest::default(),
    }
}
