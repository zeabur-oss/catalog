//! One isolated install, check, remove and inventory cycle.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use futures_util::{TryStreamExt as _, stream};
use k8s_openapi::api::core::v1::{
    Container, Event, Node, Pod, PodSpec, PodStatus, SecurityContext,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::api::{ListParams, LogParams};
use kube::runtime::wait::await_condition;
use kube::{Api, ResourceExt};
use tokio::time::timeout_at;
use zeabur_catalog_engine::detect;
use zeabur_catalog_engine::facts::facts;
use zeabur_catalog_engine::inputs::{Settings, Values};
use zeabur_catalog_engine::install::runs_on;
use zeabur_catalog_engine::installed::written;
use zeabur_catalog_engine::snapshot::{Snapshot, TemplateFile};
use zeabur_catalog_engine::steps::dynamic;
use zeabur_catalog_engine::template::{Options, TEMPLATE_LABEL};
use zeabur_catalog_format::order;
use zeabur_catalog_kube::{
    AppliedTemplate, KubeCluster, Run, apply_template, cache_dir, delete_template, install,
    load_snapshot, manifest, remove, wait_template,
};

use crate::checks::{Context, SMOKE, condition, deadline};
use crate::observation::Observation;
use crate::{Result, S3, components, idle, inventory, s3, templates};

/// A catalog subject to run in the disposable cluster.
#[derive(Debug, Clone, Copy)]
pub enum Subject<'a> {
    /// A component ID.
    Component(&'a str),
    /// A template ID.
    Template(&'a str),
}

impl Subject<'_> {
    /// Whether this trial starts the shared HTTPS object store.
    #[must_use]
    pub fn uses_s3(self) -> bool {
        let store = S3::placeholder();
        match self {
            Self::Component(id) => components::test(id, &store).s3,
            Self::Template(id) => templates::test(id, &store).s3,
        }
    }
}

/// A component or template trial. Returns a reason if the node architecture skips it.
///
/// # Errors
///
/// The cluster, API or cache cannot be opened, or installation, a check or cleanup fails.
pub async fn run(subject: Subject<'_>) -> Result<Option<String>> {
    let kubeconfig = std::env::var_os("KUBECONFIG")
        .ok_or("set KUBECONFIG to the disposable cluster's kubeconfig")?;
    let api = std::env::var_os("ZEABUR_CATALOG_API")
        .ok_or("set ZEABUR_CATALOG_API to the built catalog API directory")?;
    let api = Path::new(&api).join("v4");
    let cache = std::env::var_os("ZEABUR_CATALOG_CACHE")
        .map(PathBuf::from)
        .map_or_else(cache_dir, Ok)?;
    let snapshot = load_snapshot(&api)?;
    let cluster = KubeCluster::from_kubeconfig(kubeconfig).await?;
    let facts = facts(&cluster).await?;
    let architectures = &facts.architectures;
    let ordered = match subject {
        Subject::Component(id) => {
            order::install_order(&snapshot.components, id)?.ok_or_else(|| {
                snapshot
                    .problems
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| format!("unknown component {id}"))
            })?
        }
        Subject::Template(id) => {
            let file = template(&snapshot, id)?;
            let declaration = &file.template.template;
            if !runs_on(&declaration.architectures, architectures) {
                return Ok(Some(format!(
                    "template {id} does not run on {architectures:?}"
                )));
            }
            templates::install_order(&snapshot.components, id, &declaration.requires)?
        }
    };
    for id in &ordered {
        let file = snapshot
            .components
            .get(id)
            .ok_or("component was omitted from the API snapshot")?;
        if !runs_on(&file.declaration.architectures, architectures) {
            return Ok(Some(format!(
                "component {id} does not run on {architectures:?}"
            )));
        }
    }

    let observation = Observation::start(subject, &snapshot, &cluster, &ordered).await?;
    let mut existing: BTreeSet<_> = written(&facts.cluster).into_values().collect();
    existing.extend(
        snapshot
            .components
            .iter()
            .filter(|(_, file)| {
                !detect::running(&file.declaration.detection, &facts.cluster).is_empty()
            })
            .map(|(id, _)| id.clone()),
    );
    // A dependency the cluster already runs is kept; the subject is always installed.
    if let Subject::Component(id) = subject {
        existing.remove(id);
    }
    let before = inventory::read(&cluster).await?;
    let mut test = Trial {
        ctx: Context::new(&cluster),
        snapshot: &snapshot,
        cache: &cache,
        installed: Vec::new(),
        template: None,
        observation,
    };
    let work = timeout_at(deadline(3600), test.check(subject, &ordered, &existing)).await;
    let mut errors = match work {
        Ok(Ok(())) => Vec::new(),
        Ok(Err(error)) => vec![error.to_string()],
        Err(error) => vec![format!("test deadline: {error}")],
    };
    errors.extend(failure_logs(&cluster, &snapshot, subject, &errors).await);
    let leftovers = test.cleanup(&before, &mut errors).await;
    if let Err(error) = Box::pin(inventory::check(&cluster, &before, &leftovers)).await {
        errors.push(error.to_string());
    }
    if let Err(error) = Box::pin(inventory::clear(&cluster, &before)).await {
        errors.push(error.to_string());
    }
    let passed = errors.is_empty();
    if let Some(observation) = test.observation
        && let Err(error) = observation.finish(subject, passed)
    {
        errors.push(format!("writing observation: {error}"));
    }
    if errors.is_empty() {
        Ok(None)
    } else {
        Err(errors.join("\n").into())
    }
}

/// The work this test must undo, even if an install fails partway.
struct Trial<'a> {
    /// Shared check operations and their recorded writes.
    ctx: Context<'a>,
    /// Catalog data from the static API.
    snapshot: &'a Snapshot,
    /// Manifest cache shared with the CLI.
    cache: &'a Path,
    /// Each component attempted by this test, in dependency order.
    installed: Vec<String>,
    /// The template, if it was applied.
    template: Option<AppliedTemplate>,
    /// The full-tier environment and its sampled usage.
    observation: Option<Observation>,
}

impl Trial<'_> {
    /// Installs the subject and runs its check.
    async fn check(
        &mut self,
        subject: Subject<'_>,
        ordered: &[String],
        existing: &BTreeSet<String>,
    ) -> Result {
        for id in ordered.iter().filter(|id| !existing.contains(*id)) {
            let fixture = components::test(id, &S3::placeholder());
            let is_subject = matches!(subject, Subject::Component(name) if name == id);
            if fixture.s3 && is_subject {
                self.ctx.store = s3::start(&mut self.ctx).await?;
            }
            if let Some(script) = fixture.node_setup {
                node_setup(&mut self.ctx, script).await?;
            }
            let fixture = components::test(id, &self.ctx.store);
            let values = Values::from([(id.clone(), fixture.settings)]);
            let measure = self.observation.is_some() && is_subject;
            let before = if measure {
                idle::names(self.ctx.cluster.client()).await?
            } else {
                BTreeSet::new()
            };
            self.installed.push(id.clone());
            let run = Run {
                snapshot: self.snapshot,
                given: &values,
                manifests: &|download| manifest(self.cache, false, &download.url),
                deadline: deadline(900),
                health: fixture.health,
                // An e2e run does not wait for Let's Encrypt.
                acme_registration: false,
                on_step: None,
            };
            if is_subject && id == "reloader" {
                components::reloader::clear_history(self.ctx.cluster, &run, id).await?;
            }
            if self.observation.is_none()
                && matches!(subject, Subject::Component("metrics-server"))
                && id == "metrics-server"
            {
                Box::pin(components::metrics_server::upgrade(&self.ctx, &run)).await?;
            } else {
                install(self.ctx.cluster, &run, id)
                    .await
                    .map_err(|error| format!("installing {id}: {error}"))?;
            }
            if measure && let Some(observation) = &mut self.observation {
                let component = &self
                    .snapshot
                    .components
                    .get(id)
                    .ok_or("missing measured component")?
                    .declaration;
                let namespaces = component
                    .releases
                    .iter()
                    .filter_map(|release| release.namespace())
                    .collect();
                observation.pods =
                    idle::measure(self.ctx.cluster.client(), &namespaces, &before).await?;
            }
        }
        match subject {
            Subject::Component(id) => {
                let fixture = components::test(id, &self.ctx.store);
                self.ctx.create_namespace(SMOKE, fixture.security).await?;
                if let Some(check) = fixture.check {
                    check(&mut self.ctx).await?;
                }
                if let Some(check) = fixture.reinstall {
                    self.reinstall(id, fixture.settings).await?;
                    self.ctx.kept().await?;
                    check(&mut self.ctx).await?;
                }
            }
            Subject::Template(id) => self.template(id, ordered).await?,
        }
        Ok(())
    }

    /// Removes the component and installs it again with the same settings.
    async fn reinstall(&self, id: &str, settings: Settings) -> Result {
        let given = Values::from([(id.to_owned(), settings)]);
        let install_run = Run {
            snapshot: self.snapshot,
            given: &given,
            manifests: &|download| manifest(self.cache, false, &download.url),
            deadline: deadline(900),
            health: true,
            // An e2e run does not wait for Let's Encrypt.
            acme_registration: false,
            on_step: None,
        };
        let removal = Run {
            given: &Values::new(),
            deadline: deadline(600),
            ..install_run
        };
        remove(self.ctx.cluster, &removal, id)
            .await
            .map_err(|error| format!("removing {id} before the reinstall: {error}"))?;
        install(self.ctx.cluster, &install_run, id)
            .await
            .map_err(|error| format!("installing {id} again: {error}"))?;
        Ok(())
    }

    /// Applies a template with the same inputs the CLI renders against.
    async fn template(&mut self, id: &str, ordered: &[String]) -> Result {
        let file = template(self.snapshot, id)?;
        let declaration = &file.template.template;
        if Subject::Template(id).uses_s3() {
            self.ctx.store = s3::start(&mut self.ctx).await?;
        }
        let fixture = templates::test(id, &self.ctx.store);
        let needs_certificates = ordered.iter().any(|id| {
            self.snapshot
                .components
                .get(id)
                .is_some_and(|file| file.declaration.capability() == Some("certificates"))
        });
        if needs_certificates {
            self.ctx
                .apply_custom(
                    r"apiVersion: cert-manager.io/v1
kind: ClusterIssuer
metadata: {name: ci-selfsigned}
spec: {selfSigned: {}}
",
                )
                .await?;
            self.ctx
                .until(None, "clusterissuer/ci-selfsigned", 180, |o| {
                    condition(o, "Ready")
                })
                .await?;
        }
        let mut setup = fixture
            .setup
            .map_or_else(|| Ok(Vec::new()), |setup| setup())?;
        if fixture.s3 {
            setup.push(self.ctx.store.credential_secret()?);
        }
        self.ctx.namespace = template_namespace(id);
        let inputs = fixture.inputs(
            &declaration.inputs,
            &format!("{id}.example.test"),
            needs_certificates.then_some(templates::CLUSTER_ISSUER),
        )?;
        let options = Options {
            namespace: &self.ctx.namespace,
            inputs: &inputs,
        };
        if let Some(observation) = &mut self.observation {
            observation.versions = crate::observation::template_versions(id, file, &options)?;
        }
        let end = deadline(fixture.timeout);
        let applied = apply_template(
            self.ctx.cluster,
            id,
            &file.template,
            &file.manifests,
            options,
            &setup,
            end,
        )
        .await?;
        let applied = self.template.insert(applied);
        wait_template(self.ctx.cluster, applied, end).await?;
        if let Some(check) = fixture.check {
            check(&mut self.ctx).await?;
        }
        let selector = format!("{TEMPLATE_LABEL}!={id}");
        let unlabelled = self
            .ctx
            .pods()
            .list(&ListParams::default().labels(&selector))
            .await?;
        if !unlabelled.items.is_empty() {
            let names: Vec<_> = unlabelled.items.iter().map(ResourceExt::name_any).collect();
            return Err(format!("pods without {TEMPLATE_LABEL}={id}: {}", names.join(", ")).into());
        }
        if let Some(observation) = &mut self.observation {
            observation.pods = idle::measure(
                self.ctx.cluster.client(),
                &[self.ctx.namespace.as_str()].into(),
                &BTreeSet::new(),
            )
            .await?;
        }
        Ok(())
    }

    /// Removes the template, its fixtures and each attempted component in reverse order.
    async fn cleanup(
        &mut self,
        before: &BTreeSet<inventory::Object>,
        errors: &mut Vec<String>,
    ) -> BTreeSet<String> {
        if let Some(applied) = &self.template
            && let Err(error) = delete_template(self.ctx.cluster, applied, deadline(300)).await
        {
            errors.push(format!("removing template: {error}"));
        }
        // A fixture can carry finalizers owned by a component about to be removed.
        self.ctx.cleanup(errors).await;
        if let Err(error) = Box::pin(inventory::settle_volumes(self.ctx.cluster, before)).await {
            errors.push(format!(
                "settling volumes before removing their drivers: {error}"
            ));
        }
        let mut leftovers = BTreeSet::new();
        for id in self.installed.iter().rev() {
            match remove(
                self.ctx.cluster,
                &Run {
                    snapshot: self.snapshot,
                    given: &Values::new(),
                    manifests: &|download| manifest(self.cache, false, &download.url),
                    deadline: deadline(600),
                    health: true,
                    // An e2e run does not wait for Let's Encrypt.
                    acme_registration: false,
                    on_step: None,
                },
                id,
            )
            .await
            {
                Ok(plan) => leftovers.extend(plan.leftovers),
                Err(error) => errors.push(format!("removing {id}: {error}")),
            }
        }
        leftovers
    }
}

/// Looks up a template or names its decode error.
fn template<'a>(snapshot: &'a Snapshot, id: &str) -> Result<&'a TemplateFile> {
    snapshot.templates.get(id).ok_or_else(|| {
        snapshot
            .template_problems
            .get(id)
            .cloned()
            .unwrap_or_else(|| format!("unknown template {id}"))
            .into()
    })
}

/// Runs the setup script as a privileged Pod on each node and waits for success.
async fn node_setup(ctx: &mut Context<'_>, script: &str) -> Result {
    const NS: &str = "catalog-e2e-node-setup";
    let nodes = Api::<Node>::all(ctx.cluster.client().clone())
        .list(&ListParams::default())
        .await?
        .items;
    if nodes.is_empty() {
        return Err("node setup requires at least one node".into());
    }
    ctx.create_namespace(NS, "privileged").await?;
    let mut pods = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        let name = format!("prepare-{index}");
        let pod = Pod {
            metadata: ObjectMeta {
                name: Some(name.clone()),
                namespace: Some(NS.to_owned()),
                ..ObjectMeta::default()
            },
            spec: Some(PodSpec {
                host_pid: Some(true),
                node_name: Some(node.name_any()),
                restart_policy: Some("Never".to_owned()),
                automount_service_account_token: Some(false),
                containers: vec![Container {
                    name: "prepare".to_owned(),
                    image: Some("docker.io/library/busybox:1.38.0@sha256:a46257e06c82ad85242d0d38077d0a52d9896389ca60a1a59d3463db586e5fa4".to_owned()),
                    command: Some(["nsenter", "-t", "1", "-m", "-u", "-i", "-n", "-p", "-r", "--", "sh", "-c", script].map(str::to_owned).into()),
                    security_context: Some(SecurityContext { privileged: Some(true), ..SecurityContext::default() }),
                    ..Container::default()
                }],
                ..PodSpec::default()
            }),
            ..Pod::default()
        };
        ctx.apply_object(dynamic(&pod)?).await?;
        pods.push(name);
    }
    let end = deadline(480);
    let api = Api::<Pod>::namespaced(ctx.cluster.client().clone(), NS);
    stream::iter(pods.iter().map(|name| {
        let api = api.clone();
        Ok(async move {
            let finished = await_condition(api, name, |pod: Option<&Pod>| {
                matches!(pod.and_then(phase), Some("Succeeded" | "Failed"))
            });
            let pod = timeout_at(end, finished)
                .await
                .map_err(|error| format!("node setup Pod {name}: {error}"))??;
            if pod.as_ref().and_then(phase) != Some("Succeeded") {
                return Err(format!(
                    "node setup Pod {name} failed: {:?}",
                    pod.and_then(|pod| pod.status)
                )
                .into());
            }
            Ok(())
        })
    }))
    .try_buffer_unordered(8)
    .try_for_each(|()| async { Ok(()) })
    .await
}

/// How many lines of each container's log a failed trial prints.
const LOG_LINES: i64 = 50;

/// When a trial failed, the last lines of each container's log in the subject's namespaces, init
/// containers first. A Pod that is not ready adds its status and the events of its namespace.
async fn failure_logs(
    cluster: &KubeCluster,
    snapshot: &Snapshot,
    subject: Subject<'_>,
    errors: &[String],
) -> Option<String> {
    if errors.is_empty() {
        return None;
    }
    let namespaces: BTreeSet<String> = match subject {
        Subject::Component(id) => (snapshot.components.get(id)?.declaration.releases.iter())
            .filter_map(|release| release.namespace().map(str::to_owned))
            .collect(),
        Subject::Template(id) => [template_namespace(id)].into(),
    };
    let mut out = Vec::new();
    for namespace in namespaces {
        let api = Api::<Pod>::namespaced(cluster.client().clone(), &namespace);
        let pods = match api.list(&ListParams::default()).await {
            Ok(pods) => pods,
            Err(error) => {
                out.push(format!("listing the Pods in {namespace}: {error}"));
                continue;
            }
        };
        let mut waiting = false;
        for pod in pods {
            let name = pod.name_any();
            if let Some(status) = pod
                .status
                .as_ref()
                .filter(|status| !finished_or_ready(status))
            {
                waiting = true;
                out.push(format!(
                    "status of {namespace}/{name}: {}",
                    serde_json::to_string(status).unwrap_or_else(|error| error.to_string())
                ));
            }
            let containers = pod
                .spec
                .iter()
                .flat_map(|spec| (spec.init_containers.iter().flatten()).chain(&spec.containers));
            for container in containers {
                let params = LogParams {
                    container: Some(container.name.clone()),
                    tail_lines: Some(LOG_LINES),
                    ..LogParams::default()
                };
                let logs = match api.logs(&name, &params).await {
                    Ok(text) => text.trim_end().to_owned(),
                    Err(error) => error.to_string(),
                };
                out.push(format!(
                    "logs of {namespace}/{name} {}:\n{logs}",
                    container.name
                ));
            }
        }
        if waiting {
            let api = Api::<Event>::namespaced(cluster.client().clone(), &namespace);
            match api.list(&ListParams::default()).await {
                Ok(events) => out.extend(events.into_iter().map(|event| {
                    format!(
                        "event in {namespace}: {} {}: {}: {}",
                        event.involved_object.kind.unwrap_or_default(),
                        event.involved_object.name.unwrap_or_default(),
                        event.reason.unwrap_or_default(),
                        event.message.unwrap_or_default()
                    )
                })),
                Err(error) => out.push(format!("listing the events in {namespace}: {error}")),
            }
        }
    }
    Some(out.join("\n"))
}

/// Whether a Pod is done or ready, so that its status explains no failure.
fn finished_or_ready(status: &PodStatus) -> bool {
    status.phase.as_deref() == Some("Succeeded")
        || (status.conditions.iter().flatten())
            .any(|condition| condition.type_ == "Ready" && condition.status == "True")
}

/// The namespace that a template's trial installs into.
fn template_namespace(id: &str) -> String {
    format!("templates-e2e-{id}")
}

/// The phase of a node setup Pod.
fn phase(pod: &Pod) -> Option<&str> {
    pod.status.as_ref()?.phase.as_deref()
}
