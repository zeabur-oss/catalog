#![doc = include_str!("../README.md")]

mod output;
mod tool;
mod wait;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use k8s_openapi::jiff::Timestamp;
use kube_core::DynamicObject;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use zeabur_catalog_engine::job::{
    ChartSpec, Event, ManifestSpec, ObjectRef, Outcome, ReleaseSpec, Spec, Step, applyset_name,
    conflicts, manifest_objects, object_refs,
};
use zeabur_catalog_engine::objects::{
    CHART_NAMESPACE, CHART_VERSION, COMPONENT, FIELD_MANAGER, MANAGED_BY, MANAGED_BY_ZEABUR,
    RELEASE,
};

use crate::tool::{capture, stream};

/// Where the program keeps the charts and object files of a run.
const WORK: &str = "/tmp/work";
/// How long `helm upgrade` and the wait of one release may take.
const RELEASE_TIMEOUT: Duration = Duration::from_mins(10);
/// How long the Job waits for the Jobs of the components before it.
const AFTER_TIMEOUT: Duration = Duration::from_hours(1);
/// How long the Job waits for helm-controller to install a packaged chart with its new config.
const SETTLE_TIMEOUT: Duration = Duration::from_mins(10);
/// The label of an `ApplySet` member that names its set.
const APPLYSET_PART_OF: &str = "applyset.kubernetes.io/part-of";

/// The metadata of an `ApplySet` parent that names its members.
#[derive(Deserialize)]
struct ApplySetParent {
    metadata: k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta,
}

impl ApplySetParent {
    /// The set's id and the kinds of its members as `kubectl delete` takes them, without
    /// namespaces and CRDs.
    fn members(&self) -> (Option<&String>, Vec<String>) {
        let id = self
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get("applyset.kubernetes.io/id"));
        let kinds = self
            .metadata
            .annotations
            .as_ref()
            .and_then(|a| a.get("applyset.kubernetes.io/contains-group-kinds"))
            .into_iter()
            .flat_map(|kinds| kinds.split(','))
            .filter(|k| {
                !k.is_empty()
                    && *k != "Namespace"
                    && *k != "CustomResourceDefinition.apiextensions.k8s.io"
            })
            .map(str::to_lowercase)
            .collect();
        (id, kinds)
    }
}

/// The field manager of `helm`, which writes a chart's `crds/` as Helm itself would.
const HELM_FIELD_MANAGER: &str = "helm";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let spec = match args.as_slice() {
        [argument] => serde_json::from_str::<Spec>(argument).map_err(|e| e.to_string()),
        _ => Err("usage: zeabur-catalog-job <spec as JSON>".to_owned()),
    };
    let outcome = match spec {
        Ok(spec) => run(&spec, Path::new(WORK)),
        Err(error) => Outcome::Failed {
            release: String::new(),
            step: Step::Template,
            message: error,
        },
    };
    output::finish(&outcome);
    if outcome == Outcome::Done {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Waits for the Jobs of [`Spec::after`], then installs the releases of `spec` and removes those
/// of [`Spec::remove`], in order, and stops at the first failed step. A removal ends by deleting
/// the component's values Secrets. A failure that names fields
/// another field manager owns is [`Outcome::Conflicts`].
fn run(spec: &Spec, work: &Path) -> Outcome {
    for job in &spec.after {
        let blocked = wait::until_complete(job, Instant::now() + AFTER_TIMEOUT, |why| {
            output::emit(&Event::Blocked {
                job: job.clone(),
                message: why.to_owned(),
            });
        });
        if let Err(message) = blocked {
            return Outcome::Blocked {
                job: job.clone(),
                message,
            };
        }
    }
    for name in &spec.settle {
        output::emit(&Event::Started {
            release: name.clone(),
            step: Step::Wait,
            time: now(),
        });
        if let Err(message) = wait::until_settled(name, Instant::now() + SETTLE_TIMEOUT) {
            return Outcome::Failed {
                release: name.clone(),
                step: Step::Wait,
                message,
            };
        }
        output::emit(&Event::Done {
            release: name.clone(),
            step: Step::Wait,
            time: now(),
        });
    }
    let install = spec.releases.iter().map(|r| (r, r.steps()));
    let remove = spec.remove.iter().map(|r| (r, r.removal_steps()));
    for (i, (release, steps)) in install.chain(remove).enumerate() {
        let name = release.name();
        let mut state = Release {
            spec,
            of: release,
            dir: work.join(i.to_string()),
            chart: None,
            objects: None,
            listed: Vec::new(),
            said: RefCell::default(),
        };
        for &step in steps {
            output::emit(&Event::Started {
                release: name.to_owned(),
                step,
                time: now(),
            });
            state.said.borrow_mut().clear();
            if let Err(message) = state.step(step) {
                output::emit(&Event::Error {
                    release: name.to_owned(),
                    step,
                    time: now(),
                    message: message.clone(),
                });
                let conflicts = conflicts(&state.said.borrow().join("\n"));
                if conflicts.is_empty() {
                    return Outcome::Failed {
                        release: name.to_owned(),
                        step,
                        message,
                    };
                }
                return Outcome::Conflicts {
                    release: name.to_owned(),
                    step,
                    conflicts,
                };
            }
            output::emit(&Event::Done {
                release: name.to_owned(),
                step,
                time: now(),
            });
        }
    }
    if !spec.remove.is_empty()
        && let Err(message) = delete_values(&spec.component)
    {
        return Outcome::Failed {
            release: spec.component.clone(),
            step: Step::Prune,
            message,
        };
    }
    Outcome::Done
}

/// Deletes the values Secrets of `component` in the Job's own namespace, the last step of a
/// removal. A failed removal keeps them for the next run.
fn delete_values(component: &str) -> Result<(), String> {
    capture(Command::new("kubectl").args([
        "delete",
        "secret",
        "--ignore-not-found",
        &format!("--selector={COMPONENT}={component}"),
    ]))
    .map(drop)
}

/// Marks the `HelmChart` `name` unmanaged and clears its finalizer, so helm-controller neither
/// acts on it nor uninstalls the release when it is deleted.
fn adopt(name: &str) -> Result<(), String> {
    let patch = r#"{"metadata":{"annotations":{"helmcharts.helm.cattle.io/unmanaged":"true"},"finalizers":null}}"#;
    let found = capture(Command::new("kubectl").args([
        "get",
        "--ignore-not-found",
        "--output=name",
        "--namespace",
        CHART_NAMESPACE,
        "helmcharts.helm.cattle.io",
        name,
    ]))?;
    if found.iter().all(u8::is_ascii_whitespace) {
        return Ok(());
    }
    capture(Command::new("kubectl").args([
        "patch",
        "--namespace",
        CHART_NAMESPACE,
        "helmcharts.helm.cattle.io",
        name,
        "--type=merge",
        "--patch",
        patch,
    ]))
    .map(drop)
}

/// Deletes the `HelmChart` `name` after [`adopt`], the `ClusterRoleBinding` helm-controller
/// bound to `cluster-admin` for it, and its `HelmChartConfig` last: while that config is there,
/// a removal plans this step again.
fn retire(name: &str) -> Result<(), String> {
    adopt(name)?;
    let binding = format!("helm-{CHART_NAMESPACE}-{name}");
    for (namespace, resource, object) in retired(name, &binding) {
        let mut delete = Command::new("kubectl");
        delete.args(["delete", "--ignore-not-found"]);
        if let Some(namespace) = namespace {
            delete.args(["--namespace", namespace]);
        }
        capture(delete.args([resource, object]))?;
    }
    Ok(())
}

/// What [`retire`] deletes, in order, as `(namespace, resource, name)`.
const fn retired<'a>(
    name: &'a str,
    binding: &'a str,
) -> [(Option<&'static str>, &'static str, &'a str); 3] {
    [
        (Some(CHART_NAMESPACE), "helmcharts.helm.cattle.io", name),
        (
            None,
            "clusterrolebindings.rbac.authorization.k8s.io",
            binding,
        ),
        (
            Some(CHART_NAMESPACE),
            "helmchartconfigs.helm.cattle.io",
            name,
        ),
    ]
}

/// The resources of `kubectl api-resources --output=name` a prune deletes: all but namespaces
/// and CRDs, which can hold what others still use.
fn prunable(listed: &str) -> Vec<&str> {
    listed
        .lines()
        .map(str::trim)
        .filter(|r| {
            !r.is_empty()
                && *r != "namespaces"
                && *r != "customresourcedefinitions.apiextensions.k8s.io"
        })
        .collect()
}

/// The `(namespace, name)` of each of `found` that is not one of `keep`.
fn pruned_secrets(found: &[DynamicObject], keep: &[ObjectRef]) -> Vec<(String, String)> {
    found
        .iter()
        .filter_map(|o| Some((o.metadata.namespace.clone()?, o.metadata.name.clone()?)))
        .filter(|(namespace, name)| {
            !keep
                .iter()
                .any(|k| k.namespace.as_ref() == Some(namespace) && k.name == *name)
        })
        .collect()
}

/// The labels of the Helm release's Secrets, by which the engine finds the releases it
/// installed and their chart version. The component is the release's own, also when a
/// contributor's Job upgrades it.
fn release_labels(chart: &ChartSpec) -> String {
    format!(
        "{MANAGED_BY}={MANAGED_BY_ZEABUR},{COMPONENT}={},{RELEASE}={},{CHART_VERSION}={}",
        chart.component, chart.name, chart.version
    )
}

fn now() -> String {
    Timestamp::now().to_string()
}

/// One release as the Job runs it.
struct Release<'a> {
    spec: &'a Spec,
    of: &'a ReleaseSpec,
    /// Its own directory under the work directory.
    dir: PathBuf,
    /// The pulled chart archive.
    chart: Option<PathBuf>,
    /// The file of the objects `kubectl apply` writes.
    objects: Option<PathBuf>,
    /// The objects the release writes, from the template step.
    listed: Vec<ObjectRef>,
    /// Every line the tools of the current step wrote, which a failure keeps only the end of.
    said: RefCell<Vec<String>>,
}

impl Release<'_> {
    fn step(&mut self, step: Step) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        match (self.of, step) {
            (
                ReleaseSpec::Helm(ChartSpec {
                    helm_chart: Some(name),
                    ..
                }),
                Step::Adopt,
            ) => adopt(name),
            (
                ReleaseSpec::Helm(ChartSpec {
                    helm_chart: Some(name),
                    ..
                }),
                Step::Retire,
            ) => retire(name),
            (ReleaseSpec::Helm(chart), Step::Pull) => self.pull(chart),
            (ReleaseSpec::Helm(chart), Step::Template) => self.template_chart(chart),
            (ReleaseSpec::Helm(_), Step::Crds) => self.crds(),
            (ReleaseSpec::Helm(chart), Step::Upgrade) => self.upgrade(chart),
            (ReleaseSpec::Helm(chart), Step::Wait) => {
                let manifest =
                    capture(helm(&chart.namespace).args(["get", "manifest", &chart.release_name]))?;
                let installed = object_refs(&String::from_utf8_lossy(&manifest))?;
                self.wait(&installed)
            }
            (ReleaseSpec::Inline(inline), Step::Template) => {
                self.objects = Some(PathBuf::from(&inline.file));
                self.list()
            }
            (ReleaseSpec::Manifest(manifest), Step::Fetch) => self.fetch(manifest),
            (ReleaseSpec::Manifest(_), Step::Template) => self.list(),
            (ReleaseSpec::Inline(_) | ReleaseSpec::Manifest(_), Step::Apply) => self.apply(),
            (ReleaseSpec::Inline(_) | ReleaseSpec::Manifest(_), Step::Wait) => {
                let listed = self.listed.clone();
                self.wait(&listed)
            }
            (ReleaseSpec::Helm(chart), Step::Uninstall) => stream(
                helm(&chart.namespace).args([
                    "uninstall",
                    &chart.release_name,
                    "--ignore-not-found",
                    "--wait",
                    "--timeout",
                    &format!("{}s", RELEASE_TIMEOUT.as_secs()),
                ]),
                |line| self.message(Step::Uninstall, line),
            ),
            (ReleaseSpec::Inline(_) | ReleaseSpec::Manifest(_), Step::Prune) => self.prune(),
            (
                ReleaseSpec::Helm(ChartSpec {
                    helm_chart: None, ..
                }),
                Step::Adopt | Step::Retire,
            )
            | (ReleaseSpec::Helm(_), Step::Fetch | Step::Apply | Step::Prune)
            | (
                ReleaseSpec::Inline(_),
                Step::Adopt
                | Step::Pull
                | Step::Fetch
                | Step::Crds
                | Step::Upgrade
                | Step::Uninstall
                | Step::Retire,
            )
            | (
                ReleaseSpec::Manifest(_),
                Step::Adopt
                | Step::Pull
                | Step::Crds
                | Step::Upgrade
                | Step::Uninstall
                | Step::Retire,
            ) => Err(format!(
                "a {} release has no step {}",
                kind(self.of),
                step.as_str()
            )),
        }
    }

    /// `helm pull`, which refuses an OCI chart whose manifest has another digest; the archive of
    /// an HTTP repository is checked here.
    fn pull(&mut self, chart: &ChartSpec) -> Result<(), String> {
        let dir = self.dir.join("chart");
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut command = helm(&chart.namespace);
        command.arg("pull");
        match &chart.repo {
            Some(repo) => command.args([&chart.chart, "--version", &chart.version, "--repo", repo]),
            None => command.arg(format!(
                "{}:{}@{}",
                chart.chart, chart.version, chart.chart_digest
            )),
        };
        stream(command.arg("--destination").arg(&dir), |line| {
            self.message(Step::Pull, line);
        })?;
        let archive = fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "tgz"))
            .ok_or_else(|| format!("helm pull wrote no chart into {}", dir.display()))?;
        if chart.repo.is_some() {
            let data = fs::read(&archive).map_err(|e| format!("{}: {e}", archive.display()))?;
            check_sha256(&chart.chart, &data, &chart.chart_digest)?;
        }
        self.chart = Some(archive);
        Ok(())
    }

    /// The objects `helm template` renders, CRDs included, for the release's own values files.
    fn template_chart(&mut self, chart: &ChartSpec) -> Result<(), String> {
        let archive = self.chart()?;
        let mut command = helm(&chart.namespace);
        command
            .args(["template", &chart.release_name])
            .arg(&archive)
            .args(["--include-crds", "--kube-version", &kube_version()?]);
        for file in values_files(chart) {
            command.arg("--values").arg(file);
        }
        let rendered = capture(&mut command)?;
        self.listed = object_refs(&String::from_utf8_lossy(&rendered))?;
        self.objects_event();
        Ok(())
    }

    /// Applies the chart's `crds/` server-side as Helm's field manager, so they upgrade with it.
    fn crds(&self) -> Result<(), String> {
        let archive = self.chart()?;
        let crds = capture(Command::new("helm").args(["show", "crds"]).arg(&archive))?;
        if crds.iter().all(u8::is_ascii_whitespace) {
            return Ok(());
        }
        let file = self.write("crds.yaml", &crds)?;
        stream(
            Command::new("kubectl")
                .args([
                    "apply",
                    "--server-side",
                    &format!("--field-manager={HELM_FIELD_MANAGER}"),
                    "--filename",
                ])
                .arg(&file)
                .args(self.force()),
            |line| self.message(Step::Crds, line),
        )
    }

    fn upgrade(&self, chart: &ChartSpec) -> Result<(), String> {
        let archive = self.chart()?;
        let mut command = helm(&chart.namespace);
        command
            .args(["upgrade", "--install", &chart.release_name])
            .arg(&archive)
            .args([
                "--skip-crds",
                "--server-side=true",
                "--timeout",
                &format!("{}s", RELEASE_TIMEOUT.as_secs()),
            ])
            .args(self.force())
            .arg("--labels")
            .arg(release_labels(chart));
        for file in values_files(chart) {
            command.arg("--values").arg(file);
        }
        stream(&mut command, |line| self.message(Step::Upgrade, line))
    }

    /// Downloads each file of a manifest release, checks its SHA-256 and writes the objects.
    fn fetch(&mut self, manifest: &ManifestSpec) -> Result<(), String> {
        let mut texts = Vec::new();
        for file in &manifest.files {
            let data = capture(Command::new("curl").args([
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--connect-timeout",
                "15",
                "--max-time",
                "120",
                "--retry",
                "4",
                "--",
                &file.url,
            ]))?;
            check_sha256(&file.url, &data, &format!("sha256:{}", file.sha256))?;
            texts.push(String::from_utf8(data).map_err(|_e| format!("{} is not UTF-8", file.url))?);
        }
        let objects = manifest_objects(self.spec, manifest, &texts)?;
        self.objects = Some(self.write("objects.yaml", objects.as_bytes())?);
        Ok(())
    }

    /// The objects of the release's object file.
    fn list(&mut self) -> Result<(), String> {
        let file = self.objects_file()?;
        let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        self.listed = object_refs(&text)?;
        self.objects_event();
        Ok(())
    }

    /// `kubectl apply` of the object file into the release's `ApplySet`, which prunes what the
    /// release no longer has. kubectl 1.37 still keeps `--applyset` behind `KUBECTL_APPLYSET`.
    fn apply(&self) -> Result<(), String> {
        if self.listed.is_empty() {
            return Ok(());
        }
        let file = self.objects_file()?;
        let applyset = format!(
            "--applyset=secret/{}",
            applyset_name(&self.spec.component, self.of.name())
        );
        stream(
            Command::new("kubectl")
                .env("KUBECTL_APPLYSET", "true")
                .args([
                    "apply",
                    "--server-side",
                    &format!("--field-manager={FIELD_MANAGER}"),
                    &applyset,
                    "--prune",
                    "--namespace",
                    self.of.namespace(),
                    "--filename",
                ])
                .arg(&file)
                .args(self.force()),
            |line| self.message(Step::Apply, line),
        )
    }

    /// Deletes the members of the release's `ApplySet` but namespaces and CRDs, which stay as
    /// a removal leaves them, then its parent Secret. kubectl labels each member with the set's
    /// id and lists their kinds on the parent.
    fn prune(&self) -> Result<(), String> {
        let parent = applyset_name(&self.spec.component, self.of.name());
        let found = capture(
            Command::new("kubectl")
                .args([
                    "get",
                    "secret",
                    &parent,
                    "--ignore-not-found",
                    "--output=json",
                ])
                .args(["--namespace", self.of.namespace()]),
        )?;
        if found.iter().all(u8::is_ascii_whitespace) {
            return self.prune_labelled();
        }
        let parent_object: ApplySetParent =
            serde_json::from_slice(&found).map_err(|e| format!("Secret {parent}: {e}"))?;
        let (id, kinds) = parent_object.members();
        if let Some(id) = id
            && !kinds.is_empty()
        {
            stream(
                Command::new("kubectl")
                    .args(["delete", &kinds.join(","), "--all-namespaces", "--wait"])
                    .arg(format!("--selector={APPLYSET_PART_OF}={id}")),
                |line| self.message(Step::Prune, line),
            )?;
        }
        stream(
            Command::new("kubectl")
                .args(["delete", "secret", &parent, "--ignore-not-found"])
                .args(["--namespace", self.of.namespace()]),
            |line| self.message(Step::Prune, line),
        )
    }

    /// Deletes the objects of a release installed before it had an `ApplySet`: those with the
    /// release's labels, of every kind the cluster lists, except namespaces, CRDs and the
    /// Secrets of the component's keys ([`Spec::keep`]).
    fn prune_labelled(&self) -> Result<(), String> {
        let listed = capture(Command::new("kubectl").args([
            "api-resources",
            "--verbs=list,delete",
            "--output=name",
        ]))?;
        let listed = String::from_utf8_lossy(&listed);
        let kinds = prunable(&listed);
        let selector = format!(
            "--selector={MANAGED_BY}={MANAGED_BY_ZEABUR},{COMPONENT}={},{RELEASE}={}",
            self.spec.component,
            self.of.name()
        );
        let (secrets, others): (Vec<&str>, Vec<&str>) =
            kinds.into_iter().partition(|k| *k == "secrets");
        if !others.is_empty() {
            stream(
                Command::new("kubectl")
                    .args(["delete", &others.join(","), "--all-namespaces", "--wait"])
                    .arg(&selector),
                |line| self.message(Step::Prune, line),
            )?;
        }
        if secrets.is_empty() {
            return Ok(());
        }
        let found = capture(
            Command::new("kubectl")
                .args(["get", "secrets", "--all-namespaces", "--output=json"])
                .arg(&selector),
        )?;
        for (namespace, name) in pruned_secrets(&wait::found(&found)?, &self.spec.keep) {
            stream(
                Command::new("kubectl")
                    .args(["delete", "secret", &name, "--ignore-not-found", "--wait"])
                    .args(["--namespace", &namespace]),
                |line| self.message(Step::Prune, line),
            )?;
        }
        Ok(())
    }

    fn wait(&self, expected: &[ObjectRef]) -> Result<(), String> {
        let release = self.of.name();
        wait::until_current(
            expected,
            self.of.namespace(),
            !self.spec.skip_acme_registration,
            Instant::now() + RELEASE_TIMEOUT,
            |object, why| {
                output::emit(&Event::Waiting {
                    release: release.to_owned(),
                    object: object.clone(),
                    message: why.to_owned(),
                });
            },
        )
    }

    /// `--force-conflicts` when the Spec takes over fields another manager owns; `helm` and
    /// `kubectl` both name it so.
    const fn force(&self) -> &'static [&'static str] {
        if self.spec.force_conflicts {
            &["--force-conflicts"]
        } else {
            &[]
        }
    }

    fn chart(&self) -> Result<PathBuf, String> {
        self.chart
            .clone()
            .ok_or_else(|| "the chart was not pulled".to_owned())
    }

    fn objects_file(&self) -> Result<PathBuf, String> {
        self.objects
            .clone()
            .ok_or_else(|| "the release has no objects file".to_owned())
    }

    fn write(&self, name: &str, data: &[u8]) -> Result<PathBuf, String> {
        let file = self.dir.join(name);
        fs::write(&file, data).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(file)
    }

    fn message(&self, step: Step, line: &str) {
        self.said.borrow_mut().push(line.to_owned());
        output::emit(&Event::Message {
            release: self.of.name().to_owned(),
            step,
            message: line.to_owned(),
        });
    }

    fn objects_event(&self) {
        output::emit(&Event::Objects {
            release: self.of.name().to_owned(),
            objects: self.listed.clone(),
        });
    }
}

const fn kind(release: &ReleaseSpec) -> &'static str {
    match release {
        ReleaseSpec::Helm(_) => "helm",
        ReleaseSpec::Inline(_) => "inline",
        ReleaseSpec::Manifest(_) => "manifest",
    }
}

/// `helm` for a release in `namespace`.
fn helm(namespace: &str) -> Command {
    let mut command = Command::new("helm");
    command.args(["--namespace", namespace]);
    command
}

/// The release's values files that are mounted: the Catalog Secret is always there, a layer a
/// person or Zeabur has not written yet is not.
fn values_files(chart: &ChartSpec) -> impl Iterator<Item = &String> {
    chart.values.iter().filter(|f| Path::new(f).exists())
}

/// The Kubernetes version kube-apiserver reports, for `helm template --kube-version`.
fn kube_version() -> Result<String, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Versions {
        server_version: Version,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Version {
        git_version: String,
    }
    let out = capture(Command::new("kubectl").args(["version", "--output=json"]))?;
    let versions: Versions = serde_json::from_slice(&out).map_err(|e| e.to_string())?;
    Ok(versions.server_version.git_version)
}

/// Fails unless `data` has the `sha256:<hex>` digest `want`.
fn check_sha256(what: &str, data: &[u8], want: &str) -> Result<(), String> {
    let got = format!("sha256:{}", hex(&Sha256::digest(data)));
    if got.eq_ignore_ascii_case(want) {
        Ok(())
    } else {
        Err(format!("{what} has {got}, and Zeabur Catalog lists {want}"))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .flat_map(|b| [b >> 4, b & 0xF])
        .filter_map(|n| char::from_digit(u32::from(n), 16))
        .collect()
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::core::v1::Secret;
    use kube_core::ApiResource;
    use zeabur_catalog_engine::plan::Action;

    use super::*;

    #[test]
    fn a_file_whose_digest_differs_from_the_catalogs_is_refused() {
        let empty = "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(check_sha256("empty", b"", empty), Ok(()));
        let error = check_sha256("changed", b"x", empty).unwrap_err();
        assert!(error.starts_with("changed has sha256:2d71"), "{error}");
    }

    #[test]
    fn a_values_layer_that_is_not_mounted_is_left_out() {
        let chart = ChartSpec {
            component: "web".to_owned(),
            name: "web".to_owned(),
            release_name: "web".to_owned(),
            namespace: "web".to_owned(),
            chart: "web".to_owned(),
            repo: None,
            version: "1.0.0".to_owned(),
            chart_digest: String::new(),
            values: vec![
                env!("CARGO_MANIFEST_PATH").to_owned(),
                "/values/web/person.yaml".to_owned(),
            ],
            helm_chart: None,
        };
        let files: Vec<&String> = values_files(&chart).collect();
        assert_eq!(files, [env!("CARGO_MANIFEST_PATH")]);
    }

    #[test]
    fn a_release_is_labelled_with_its_own_component_whichever_job_upgrades_it() {
        let traefik = ChartSpec {
            component: "traefik".to_owned(),
            name: "traefik".to_owned(),
            release_name: "traefik".to_owned(),
            namespace: "kube-system".to_owned(),
            chart: "traefik".to_owned(),
            repo: None,
            version: "39.0.0".to_owned(),
            chart_digest: String::new(),
            values: Vec::new(),
            helm_chart: None,
        };
        let labels = release_labels(&traefik);
        assert!(labels.contains(&format!("{COMPONENT}=traefik,{RELEASE}=traefik,")));
    }

    #[test]
    fn a_release_stops_at_its_first_failed_step_and_reports_it() {
        let spec = Spec {
            component: "web".to_owned(),
            action: Action::Install,
            source_digest: String::new(),
            catalog_version: String::new(),
            remove: Vec::new(),
            settle: Vec::new(),
            releases: vec![ReleaseSpec::Inline(
                zeabur_catalog_engine::job::ObjectsSpec {
                    name: "objects".to_owned(),
                    namespace: "web".to_owned(),
                    file: "/nonexistent/objects.yaml".to_owned(),
                },
            )],
            after: Vec::new(),
            force_conflicts: false,
            skip_acme_registration: false,
            keep: Vec::new(),
        };
        let work = std::env::temp_dir().join(format!("catalog-job-{}", std::process::id()));
        let outcome = run(&spec, &work);
        let Outcome::Failed { release, step, .. } = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!((release.as_str(), step), ("objects", Step::Template));
        fs::remove_dir_all(work).unwrap();
    }

    /// Given the Secrets with a release's labels that an install before the component had Jobs
    /// wrote, when the release is pruned by labels, then the Secrets of the component's keys stay.
    #[test]
    fn a_prune_without_an_applyset_leaves_the_secrets_of_the_keys() {
        let secret = |namespace: &str, name: &str| {
            let mut object = DynamicObject::new(name, &ApiResource::erase::<Secret>(&()));
            object.metadata.namespace = Some(namespace.to_owned());
            object
        };
        let found = [
            secret("crowdsec", "crowdsec-bouncer-key"),
            secret("crowdsec", "crowdsec-lapi"),
            secret("crowdsec", "crowdsec-agent-tls"),
            secret("other", "crowdsec-lapi"),
        ];
        let keep = ["crowdsec-bouncer-key", "crowdsec-lapi"].map(|name| ObjectRef {
            api_version: "v1".to_owned(),
            kind: "Secret".to_owned(),
            namespace: Some("crowdsec".to_owned()),
            name: name.to_owned(),
        });
        assert_eq!(
            pruned_secrets(&found, &keep),
            [
                ("crowdsec".to_owned(), "crowdsec-agent-tls".to_owned()),
                ("other".to_owned(), "crowdsec-lapi".to_owned()),
            ]
        );
    }

    #[test]
    fn a_retire_deletes_the_config_last() {
        let resources: Vec<&str> = retired("traefik", "helm-kube-system-traefik")
            .iter()
            .map(|(_, resource, _)| *resource)
            .collect();
        assert_eq!(resources.last(), Some(&"helmchartconfigs.helm.cattle.io"));
    }

    #[test]
    fn a_prune_without_an_applyset_leaves_namespaces_and_crds() {
        let listed =
            "pods\nnamespaces\ndeployments.apps\ncustomresourcedefinitions.apiextensions.k8s.io\n";
        assert_eq!(prunable(listed), ["pods", "deployments.apps"]);
    }

    #[test]
    fn conflicts_are_read_from_every_line_a_step_said() {
        let spec = Spec {
            component: "web".to_owned(),
            action: Action::Install,
            source_digest: String::new(),
            catalog_version: String::new(),
            releases: Vec::new(),
            remove: Vec::new(),
            settle: Vec::new(),
            after: Vec::new(),
            force_conflicts: false,
            skip_acme_registration: false,
            keep: Vec::new(),
        };
        let of = ReleaseSpec::Inline(zeabur_catalog_engine::job::ObjectsSpec {
            name: "objects".to_owned(),
            namespace: "web".to_owned(),
            file: String::new(),
        });
        let state = Release {
            spec: &spec,
            of: &of,
            dir: PathBuf::new(),
            chart: None,
            objects: None,
            listed: Vec::new(),
            said: RefCell::default(),
        };
        state.message(
            Step::Apply,
            "error: Apply failed with 30 conflicts: conflicts with \"person\":",
        );
        for i in 0..30 {
            state.message(Step::Apply, &format!("- .data.key{i}"));
        }
        let found = conflicts(&state.said.borrow().join("\n"));
        assert_eq!(found.len(), 30);
        assert!(found.iter().all(|c| c.manager == "person"));
    }

    #[test]
    fn a_prune_deletes_the_member_kinds_but_namespaces_and_crds() {
        let parent: ApplySetParent = serde_json::from_value(serde_json::json!({
            "metadata": {
                "labels": {"applyset.kubernetes.io/id": "applyset-abc-v1"},
                "annotations": {"applyset.kubernetes.io/contains-group-kinds":
                    "ClusterIssuer.cert-manager.io,CustomResourceDefinition.apiextensions.k8s.io,Namespace,Secret"},
            },
        }))
        .unwrap();
        let (id, kinds) = parent.members();
        assert_eq!(id.map(String::as_str), Some("applyset-abc-v1"));
        assert_eq!(kinds, ["clusterissuer.cert-manager.io", "secret"]);
    }
}
