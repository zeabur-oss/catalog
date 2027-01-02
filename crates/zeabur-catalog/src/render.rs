//! `zeabur-catalog render`: the objects of every release of every component, on each Kubernetes
//! version of `config/kubernetes.yaml`, checked with kubeconform,
//! and of every template, checked with the template lint.
//!
//! Helm renders the charts. This module only composes the values that the catalog owns, and
//! fetches charts and manifests into a cache.

mod architectures;
mod crd_releases;
mod registry;
pub(crate) mod template;

use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::{
    CustomResourceDefinition, JSONSchemaProps, JSONSchemaPropsOrArray, JSONSchemaPropsOrBool,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::Deserialize;
#[expect(
    clippy::disallowed_types,
    reason = "rendered objects are YAML documents of any kind"
)]
use serde_json::Value;
use sha2::{Digest, Sha256};
use zeabur_catalog_e2e::components::release_values_with_test;
use zeabur_catalog_engine::inputs::Settings;
use zeabur_catalog_engine::{kube_version, pod_security};
use zeabur_catalog_format::Catalog;
use zeabur_catalog_format::common::{Architecture, PodSecurity};
use zeabur_catalog_format::component::{
    Component, HelmRelease, ManifestRelease, Release, default_accounts,
};
use zeabur_catalog_format::contributions::Contributions;
use zeabur_catalog_format::problem::{
    FieldPath, ObjectName, Problem, Problems, RenderProblem, Rendering,
};

/// `config/kubernetes.yaml`: the versions every component is rendered against.
#[derive(Deserialize)]
struct Kubernetes {
    versions: Vec<String>,
}

/// The folder of the Kubernetes schemas, in the layout of yannh/kubernetes-json-schema. The dev
/// shell of `flake.nix` sets it.
pub(crate) const KUBERNETES_SCHEMAS: &str = "ZEABUR_CATALOG_KUBERNETES_SCHEMAS";

/// The Kubernetes versions of `config/kubernetes.yaml`, oldest first.
pub(crate) fn kube_versions(root: &Path) -> Result<Vec<String>, String> {
    let path = root.join("config/kubernetes.yaml");
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file: Kubernetes =
        serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(file.versions)
}

/// Where pulled charts and downloaded manifests stay between runs.
pub(crate) struct Cache {
    dir: PathBuf,
    /// Fail on an entry that is not in the cache instead of fetching it.
    offline: bool,
}

impl Cache {
    /// The cache in `dir`. An `offline` cache never runs `helm pull` or `curl`.
    pub(crate) const fn at(dir: PathBuf, offline: bool) -> Self {
        Self { dir, offline }
    }

    /// `catalog` in the user's cache directory.
    pub(crate) fn user() -> Result<Self, String> {
        zeabur_catalog_kube::cache_dir().map(|dir| Self::at(dir, false))
    }

    /// The entry of `parts`: the SHA-256 of the parts, so different parts never share one.
    fn entry(&self, kind: &str, parts: &[&str]) -> PathBuf {
        self.dir
            .join(kind)
            .join(hex(&Sha256::digest(parts.join("\0"))))
    }

    /// `helm` with this cache's own repositories and registry logins, not the user's.
    fn helm(&self) -> Command {
        let mut cmd = Command::new("helm");
        let helm = self.dir.join("helm");
        cmd.env("HELM_REPOSITORY_CONFIG", helm.join("repositories.yaml"))
            .env("HELM_REPOSITORY_CACHE", helm.join("repository"))
            .env("HELM_REGISTRY_CONFIG", helm.join("registry.json"));
        cmd
    }

    /// The `.tgz` of the chart of `release`, pulled once. With a `chartDigest`, it fails unless
    /// the chart has that digest.
    fn chart(&self, release: &HelmRelease) -> Result<PathBuf, String> {
        let repo = release.repo.as_deref().unwrap_or_default();
        let dir = self.entry(
            "charts",
            &[
                repo,
                &release.chart,
                &release.version,
                &release.chart_digest,
            ],
        );
        if tgz(&dir).is_none() {
            self.online(&format!("the chart {} {}", release.chart, release.version))?;
            fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let mut cmd = self.helm();
            cmd.arg("pull");
            if !repo.is_empty() {
                cmd.args([
                    &release.chart,
                    "--version",
                    &release.version,
                    "--repo",
                    repo,
                ]);
            } else if release.chart_digest.is_empty() {
                cmd.args([&release.chart, "--version", &release.version]);
            } else {
                // Helm refuses an OCI chart whose manifest has another digest.
                cmd.arg(format!(
                    "{}:{}@{}",
                    release.chart, release.version, release.chart_digest
                ));
            }
            run(cmd.arg("--destination").arg(&dir))?;
        }
        let chart = tgz(&dir).ok_or_else(|| {
            format!(
                "helm pull {}: expected one chart in {}",
                release.chart,
                dir.display()
            )
        })?;
        if !repo.is_empty() && !release.chart_digest.is_empty() {
            let data = fs::read(&chart).map_err(|e| format!("{}: {e}", chart.display()))?;
            let what = format!("{} {}", release.chart, release.version);
            if let Err(e) = check_digest(&what, &data, &release.chart_digest) {
                fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                return Err(e);
            }
        }
        Ok(chart)
    }

    /// Fails if the cache is offline: `what` is not in it.
    fn online(&self, what: &str) -> Result<(), String> {
        if self.offline {
            return Err(format!(
                "{what} is not in the cache {}; fill it with zeabur-catalog fetch",
                self.dir.display()
            ));
        }
        Ok(())
    }

    /// Puts what `release` renders from (its chart or the bodies of its URLs) into the cache.
    pub(crate) fn fetch(&self, release: &Release) -> Result<(), String> {
        match release {
            Release::Helm(helm) => self.chart(helm).map(drop),
            Release::Manifest(manifest) => self.manifests(manifest).map(drop),
            Release::Inline(_) | Release::Unknown => Ok(()),
        }
    }

    /// The body of `url`, downloaded once.
    pub(crate) fn download(&self, url: &str) -> Result<Vec<u8>, String> {
        zeabur_catalog_kube::manifest(&self.dir, self.offline, url)
    }

    /// The objects of the URLs of `release`, each checked against its `urlDigests` entry.
    fn manifests(&self, release: &ManifestRelease) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        for (i, url) in release.resolved_urls().iter().enumerate() {
            let data = self.download(url)?;
            if let Some(want) = release.url_digests.get(i) {
                check_digest(url, &data, want)?;
            }
            out.extend_from_slice(&data);
            out.extend_from_slice(b"\n---\n");
        }
        Ok(out)
    }

    /// The objects of `release` of the component `id` at `kube_version`, with what other
    /// components contribute and the test values of `e2e`.
    pub(crate) fn render(
        &self,
        e2e: &Settings,
        release: &Release,
        kube_version: &str,
        contributions: &Contributions,
        id: &str,
    ) -> Result<Vec<u8>, String> {
        match release {
            Release::Helm(helm) => {
                let chart = self.chart(helm)?;
                let values = release_values_with_test(e2e, helm, contributions.to(id, &helm.name));
                // JSON is YAML that every YAML reader takes the same way. Helm reads `-f -` from
                // stdin, so concurrent renders share no values file.
                let json = serde_json::to_vec(&values).map_err(|e| e.to_string())?;
                let mut cmd = self.helm();
                cmd.args(["template", helm.helm_name()])
                    .arg(&chart)
                    .args(["--namespace", &helm.namespace, "--include-crds"])
                    .args(["--kube-version", kube_version, "-f", "-"]);
                run_with_input(&mut cmd, &json)
            }
            Release::Manifest(manifest) => self.manifests(manifest),
            Release::Inline(inline) => Ok(inline.manifests.clone().into_bytes()),
            Release::Unknown => Err("a release of an unknown type".to_owned()),
        }
    }
}

/// Puts the chart or the URL bodies of every release of every component into `cache`: what
/// `zeabur-catalog api` renders from.
pub(crate) fn fetch(root: &Path, cache: &Cache) -> Result<(), String> {
    let catalog = Catalog::read(root).map_err(|e| e.to_string())?;
    for (id, component) in &catalog.components {
        for release in &component.releases {
            cache.fetch(release).map_err(|e| format!("{id}: {e}"))?;
        }
    }
    Ok(())
}

/// Whether an install on the Kubernetes version writes `release`.
pub(crate) fn installs_on(release: &Release, version: &str) -> bool {
    (release.kube_version()).is_none_or(|range| kube_version::admits(range, version) == Some(true))
}

/// The one `.tgz` in `dir`.
fn tgz(dir: &Path) -> Option<PathBuf> {
    let found: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "tgz"))
        .collect();
    match found.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// `bytes` in lowercase hexadecimal.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .flat_map(|b| [b >> 4, b & 0xF])
        .filter_map(|n| char::from_digit(u32::from(n), 16))
        .collect()
}

/// Fails unless `data` has the digest `want` (`sha256:<hex>`).
fn check_digest(what: &str, data: &[u8], want: &str) -> Result<(), String> {
    let got = format!("sha256:{}", hex(&Sha256::digest(data)));
    if got == want {
        Ok(())
    } else {
        Err(format!("{what}: the digest is {got}, not {want}"))
    }
}

/// Runs `cmd` and returns its stdout; a failure carries its stderr.
fn run(cmd: &mut Command) -> Result<Vec<u8>, String> {
    run_with_input(cmd, &[])
}

/// Runs `cmd` with `input` on its stdin and returns its stdout.
fn run_with_input(cmd: &mut Command, input: &[u8]) -> Result<Vec<u8>, String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{name}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input)
            .map_err(|e| format!("{name}: stdin: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("{name}: {e}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy()).collect();
    Err(format!(
        "{name} {}: {}: {}",
        args.join(" "),
        out.status,
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

/// Renders the components and templates `ids` (all of them when empty), and checks them. A
/// component renders into `out/<version>/components/<id>/<release>.yaml` and is checked with
/// kubeconform. A template renders with its e2e values into `out/<version>/templates/<id>.yaml`,
/// with the components its e2e run installs, and is checked with the template lint and then
/// kubeconform. It returns the problems.
///
/// Without [`KUBERNETES_SCHEMAS`] it renders and lints, and says that kubeconform did not run.
pub(crate) fn render(root: &Path, ids: &[String], out: &Path) -> Result<Vec<Problem>, String> {
    let catalog = Catalog::read(root).map_err(|e| e.to_string())?;
    let lint = crate::lint::Config::read(root, &catalog)?;
    let (components, templates) = selection(&catalog, ids)?;
    let versions = kube_versions(root)?;
    let kubernetes = kubernetes_schemas(&versions)?;
    let cache = Cache::user()?;
    let contributions = Contributions::of(
        &catalog.components,
        catalog.components.keys().map(String::as_str),
    );
    let staging = stage(out, versions.iter().chain(&components).chain(&templates))?;
    let staged = component_dirs(staging.path().join("render"), &versions, &components)?;
    let schemas = staging.path().join("schemas");
    let mut problems = Vec::new();
    for (id, component) in &catalog.components {
        if !components.contains(id) {
            continue;
        }
        let mut found = Problems::new(&Path::new("components").join(id).join("component.yaml"));
        let e2e = component_e2e(id);
        let accounts = default_accounts(component);
        let mut webhook = false;
        let mut crds = Vec::new();
        let mut rendered = Vec::new(); // on the oldest version, for `architectures`
        let mut seen = crd_releases::Seen::default();
        for release in accounts.iter().chain(&component.releases) {
            let name = release.name().unwrap_or_default();
            for version in versions.iter().filter(|v| installs_on(release, v)) {
                let on = Rendering {
                    release: name.to_owned(),
                    version: version.clone(),
                };
                let objects = match cache.render(&e2e, release, version, &contributions, id) {
                    Ok(objects) => objects,
                    Err(message) => {
                        found.push(FieldPath::root(), RenderProblem::Failed { on, message });
                        continue;
                    }
                };
                let dir = staged.join(version).join("components").join(id);
                write_release(&dir, name, &objects)?;
                let docs = match documents(&objects) {
                    Ok(docs) => docs,
                    Err(message) => {
                        found.push(FieldPath::root(), RenderProblem::NotYaml { on, message });
                        continue;
                    }
                };
                if let Err(message) = crd_schemas(&docs, &schemas) {
                    let on = on.clone();
                    found.push(FieldPath::root(), RenderProblem::CrdSchemas { on, message });
                }
                let first = versions.first() == Some(version);
                if first && let Err(message) = seen.note(release, name, &objects, &docs) {
                    let on = on.clone();
                    found.push(FieldPath::root(), RenderProblem::NotYaml { on, message });
                }
                webhook |= docs.iter().any(is_webhook);
                crds.extend(docs.iter().filter_map(crd_scope));
                let images =
                    unpinned_allowed(release, lint.unpinned_images.get(id)).filter(|_| first);
                for refused in refusals(&on, component.security.pod_security, images, &docs) {
                    found.push(FieldPath::root(), refused);
                }
                // Only `helm test` creates a test hook, so its images and nodes do not count.
                rendered.extend(docs.into_iter().filter(|doc| first && !is_test_hook(doc)));
                // Reject charts that generate fresh secrets or certificates.
                if first
                    && matches!(release, Release::Helm(_))
                    && cache
                        .render(&e2e, release, version, &contributions, id)
                        .is_ok_and(|again| again != objects)
                {
                    found.push(FieldPath::root(), RenderProblem::NotReproducible { on });
                }
            }
        }
        seen.problems(&mut found);
        architecture_problems(&cache, &component.architectures, &rendered, &mut found);
        whole_render_problems(component, webhook, &crds, &mut found);
        problems.extend(found.into_vec());
        crate::output::info(&format!("rendered {id}"));
    }
    if let Some(kubernetes) = &kubernetes {
        problems.extend(check_components(&versions, &staged, &schemas, kubernetes));
    }
    for id in templates {
        problems.extend(template::check(
            &catalog,
            &lint,
            &id,
            &versions,
            &staged,
            kubernetes.as_deref(),
            &cache,
        )?);
    }
    if problems.is_empty() {
        publish(&staged, out, &versions).map(|()| problems)
    } else {
        keep_failed(&staged, out).map(|()| problems)
    }
}

/// Writes the rendered `objects` of the release `name` into `dir`.
fn write_release(dir: &Path, name: &str, objects: &[u8]) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !is_path_part(name) {
        return Err(format!("invalid release name {name:?}"));
    }
    let file = dir.join(format!("{name}.yaml"));
    fs::write(&file, objects).map_err(|e| format!("{}: {e}", file.display()))
}

/// Adds what the render of `component` as a whole finds: whether it serves a `webhook` without a
/// health check, and the scope of its health checks against `crds`, the group, kind and scope of
/// each CRD it renders.
fn whole_render_problems(
    component: &Component,
    webhook: bool,
    crds: &[(String, String, bool)],
    found: &mut Problems,
) {
    if webhook && component.health.is_empty() {
        found.push(FieldPath::root(), RenderProblem::WebhookWithoutHealth);
    }
    // `check` judges the kinds it knows; the CRDs of the render give the scope of the rest.
    let scope = |group: &str, kind: &str| {
        crds.iter()
            .find(|(g, k, _)| g == group && k == kind)
            .filter(|_| crate::check::builtin_scope(group, kind).is_none())
            .map(|(_, _, namespaced)| *namespaced)
    };
    crate::check::health_scope_problems(component, scope, found);
}

/// Adds what `architectures` finds in `docs`, the objects of a component or template, at the
/// field `architectures`.
#[expect(
    clippy::disallowed_types,
    reason = "a rendered object may be of any kind"
)]
pub(crate) fn architecture_problems(
    cache: &Cache,
    architectures: &[Architecture],
    docs: &[Value],
    found: &mut Problems,
) {
    let lookup = |image: &str| registry::architectures(cache, image);
    for problem in architectures::problems(architectures, docs, lookup) {
        found.push(FieldPath::root().key("architectures"), problem);
    }
}

/// The component's Rust test data with a placeholder store.
pub(crate) fn component_e2e(id: &str) -> Settings {
    zeabur_catalog_e2e::components::settings(id, &zeabur_catalog_e2e::S3::placeholder())
}

/// The components and templates that `ids` select: every one when `ids` is empty, and with a
/// template the components its e2e run installs.
fn selection(
    catalog: &Catalog,
    ids: &[String],
) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let mut components = BTreeSet::new();
    let mut templates = BTreeSet::new();
    for id in ids {
        if catalog.components.contains_key(id) {
            components.insert(id.clone());
        } else if let Some(dir) = catalog.templates.get(id) {
            templates.insert(id.clone());
            let installs = template::installs(catalog, id, dir);
            // A missing requirement is reported by the template check.
            components.extend(installs.unwrap_or_default());
        } else {
            return Err(format!("no component or template {id}"));
        }
    }
    if ids.is_empty() {
        components.extend(catalog.components.keys().cloned());
        templates.extend(catalog.templates.keys().cloned());
    }
    Ok((components, templates))
}

fn stage<'a>(
    out: &Path,
    mut parts: impl Iterator<Item = &'a String>,
) -> Result<tempfile::TempDir, String> {
    if let Some(bad) = parts.find(|part| !is_path_part(part)) {
        return Err(format!("invalid render path segment {bad:?}"));
    }
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    // A killed process can leave files behind. Keep them out of the published tree.
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    tempfile::Builder::new()
        .prefix(".catalog-")
        .tempdir_in(parent)
        .map_err(|e| format!("{}: {e}", parent.display()))
}

/// Check the destinations first. Replace one component directory or template file at a time.
fn publish(staged: &Path, out: &Path, versions: &[String]) -> Result<(), String> {
    let mut pending = Vec::new();
    for version in versions {
        let version_dir = out.join(version);
        for kind in ["components", "templates"] {
            let source = staged.join(version).join(kind);
            let entries = match fs::read_dir(&source) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("{}: {e}", source.display())),
            };
            let dest = version_dir.join(kind);
            for dir in [&version_dir, &dest] {
                if let Err(e) = fs::create_dir(dir)
                    && !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
                {
                    return Err(format!("{}: {e}", dir.display()));
                }
            }
            for entry in entries {
                let entry = entry.map_err(|e| format!("{}: {e}", source.display()))?;
                let to = dest.join(entry.file_name());
                pending.push((entry.path(), to));
            }
        }
    }
    for (from, to) in pending {
        if from.is_dir() {
            replace_dir(&from, &to)?;
        } else {
            fs::rename(from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
    }
    Ok(())
}

/// Makes the folder of each component in `staged`, so that one without a release for a version
/// replaces its earlier output with nothing.
fn component_dirs(
    staged: PathBuf,
    versions: &[String],
    components: &BTreeSet<String>,
) -> Result<PathBuf, String> {
    for version in versions {
        for id in components {
            let dir = staged.join(version).join("components").join(id);
            fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
    }
    Ok(staged)
}

/// Leaves a failed render where a person can look at it.
fn keep_failed(staged: &Path, out: &Path) -> Result<(), String> {
    let failed = PathBuf::from(format!("{}-failed", out.display()));
    replace_dir(staged, &failed)?;
    crate::output::info(&format!("the failed render is in {}", failed.display()));
    Ok(())
}

fn replace_dir(from: &Path, to: &Path) -> Result<(), String> {
    match fs::remove_dir_all(to) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ if from.exists() => fs::rename(from, to),
        _ => Ok(()),
    }
    .map_err(|e| format!("{}: {e}", to.display()))
}

/// The folder that [`KUBERNETES_SCHEMAS`] names, with the schemas of each of `versions`, or
/// nothing when it is not set.
fn kubernetes_schemas(versions: &[String]) -> Result<Option<PathBuf>, String> {
    let Some(dir) = std::env::var_os(KUBERNETES_SCHEMAS).map(PathBuf::from) else {
        crate::output::info(&format!(
            "kubeconform does not check the objects: {KUBERNETES_SCHEMAS} is not set. nix develop \
             sets it; without Nix, set it to a checkout of \
             https://github.com/yannh/kubernetes-json-schema"
        ));
        return Ok(None);
    };
    has_versions(&dir, versions)?;
    Ok(Some(dir))
}

/// Fails unless `dir` has the schemas of each of `versions`.
fn has_versions(dir: &Path, versions: &[String]) -> Result<(), String> {
    for version in versions {
        let name = format!("v{version}-standalone-strict");
        if !dir.join(&name).is_dir() {
            return Err(format!(
                "config/kubernetes.yaml names Kubernetes {version}, but {} has no schemas for it: \
                 move rev and hash of kubernetes-schemas in flake.nix to a commit of \
                 yannh/kubernetes-json-schema that has {name}",
                dir.display()
            ));
        }
    }
    Ok(())
}

/// Checks `path` with kubeconform for Kubernetes `version`, with the CRDs in `schemas`, the
/// Kubernetes schemas in `kubernetes` and with `args`. It returns what kubeconform says, as an
/// error when the check fails.
fn kubeconform(
    version: &str,
    schemas: &Path,
    kubernetes: &Path,
    args: &[&str],
    path: &Path,
) -> Result<String, String> {
    let output = Command::new("kubeconform")
        .args(["-kubernetes-version", version, "-strict"])
        .arg("-schema-location")
        .arg(format!(
            "{}/{{{{.Group}}}}/{{{{.ResourceKind}}}}_{{{{.ResourceAPIVersion}}}}.json",
            schemas.display()
        ))
        .arg("-schema-location")
        .arg(kubernetes)
        .args(args)
        .arg(path)
        .output()
        .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let said = format!("{}{}", stdout.trim(), stderr.trim());
    if output.status.success() {
        Ok(said)
    } else {
        Err(format!("{}: {said}", output.status))
    }
}

/// Checks the rendered components of each version against its schemas in `kubernetes` and the CRDs
/// in `schemas`.
fn check_components(
    versions: &[String],
    out: &Path,
    schemas: &Path,
    kubernetes: &Path,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    for version in versions {
        let dir = out.join(version).join("components");
        if !dir.exists() {
            continue;
        }
        let args = ["-summary", "-skip", "CustomResourceDefinition"];
        let message = match kubeconform(version, schemas, kubernetes, &args, &dir) {
            Ok(summary) => {
                crate::output::info(&summary);
                continue;
            }
            Err(message) => message,
        };
        let mut found = Problems::new(&out.join(version));
        found.push(FieldPath::root(), RenderProblem::Kubeconform { message });
        problems.extend(found.into_vec());
    }
    problems
}

/// The kind and metadata of a rendered object of any kind.
#[derive(Default, Deserialize)]
struct Head {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    metadata: ObjectMeta,
}

impl Head {
    /// The kind and metadata of `doc`; empty when they do not read, as for an object without
    /// them.
    #[expect(
        clippy::disallowed_types,
        reason = "a rendered object may be of any kind"
    )]
    fn of(doc: &Value) -> Self {
        Self::deserialize(doc).unwrap_or_default()
    }
}

/// Whether `doc` is a Helm test hook, an object that only `helm test` creates.
#[expect(
    clippy::disallowed_types,
    reason = "rendered objects are YAML documents of any kind"
)]
fn is_test_hook(doc: &Value) -> bool {
    Head::of(doc)
        .metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get("helm.sh/hook"))
        .is_some_and(|h| h.contains("test"))
}

/// What the catalog refuses in the objects of a release, rendered `on`: pods below `level`, and,
/// when `images` lists the images allowed without a digest, every other image without one. Helm
/// test hooks are skipped, because only `helm test` creates them.
#[expect(
    clippy::disallowed_types,
    reason = "a rendered object may be of any kind"
)]
fn refusals(
    on: &Rendering,
    level: PodSecurity,
    images: Option<&[String]>,
    docs: &[Value],
) -> Vec<RenderProblem> {
    let mut out = Vec::new();
    for doc in docs {
        if is_test_hook(doc) {
            continue;
        }
        let head = Head::of(doc);
        let object = ObjectName {
            kind: head.kind,
            name: head.metadata.name.unwrap_or_default(),
        };
        if let Some(allowed) = images
            && object.kind.ends_with("ImageCatalog")
        {
            out.extend(catalog_images(doc, allowed, &object, on));
        }
        let template = match pod_security::pod_template(doc) {
            Ok(Some(template)) => template,
            Ok(None) => continue,
            Err(e) => {
                let (on, message) = (on.clone(), e.to_string());
                out.push(RenderProblem::InvalidPod {
                    on,
                    object,
                    message,
                });
                continue;
            }
        };
        let spec = template.spec.unwrap_or_default();
        if let Some(refusal) =
            pod_security::check(level, &template.metadata.unwrap_or_default(), &spec)
        {
            out.push(RenderProblem::PodSecurity {
                on: on.clone(),
                object: object.clone(),
                level,
                refusal: refusal.to_string(),
            });
        }
        let Some(allowed) = images else { continue };
        let ephemeral = spec
            .ephemeral_containers
            .iter()
            .flatten()
            .map(|c| (&c.name, &c.image));
        let containers = spec
            .init_containers
            .iter()
            .flatten()
            .chain(&spec.containers);
        for (container, image) in containers.map(|c| (&c.name, &c.image)).chain(ephemeral) {
            let image = image.as_deref().unwrap_or_default();
            if !pinned(image) && !allowed.iter().any(|a| a == without_tag(image)) {
                out.push(RenderProblem::UnpinnedImage {
                    on: on.clone(),
                    object: object.clone(),
                    container: container.clone(),
                    image: image.to_owned(),
                });
            }
        }
    }
    out
}

/// The `spec` of a CloudNativePG `ClusterImageCatalog` or `ImageCatalog`.
#[derive(Debug, Default, Deserialize)]
struct CatalogObject {
    #[serde(default)]
    spec: CatalogSpec,
}

#[derive(Debug, Default, Deserialize)]
struct CatalogSpec {
    #[serde(default)]
    images: Vec<CatalogImage>,
}

#[derive(Debug, Default, Deserialize)]
struct CatalogImage {
    #[serde(default)]
    major: u32,
    #[serde(default)]
    image: String,
}

/// The images of a CloudNativePG `ClusterImageCatalog` or `ImageCatalog` that have no digest and
/// that `allowed` does not list. Pods of a Cluster that names a catalog run these images.
#[expect(
    clippy::disallowed_types,
    reason = "a rendered object may be of any kind"
)]
fn catalog_images(
    doc: &Value,
    allowed: &[String],
    object: &ObjectName,
    on: &Rendering,
) -> Vec<RenderProblem> {
    let catalog = CatalogObject::deserialize(doc).unwrap_or_default();
    catalog
        .spec
        .images
        .into_iter()
        .filter(|entry| {
            !pinned(&entry.image) && !allowed.iter().any(|a| a == without_tag(&entry.image))
        })
        .map(|entry| RenderProblem::UnpinnedImage {
            on: on.clone(),
            object: object.clone(),
            container: format!("major {}", entry.major),
            image: entry.image,
        })
        .collect()
}

/// The images a release may use without a digest, or `None` when its images are not checked: a
/// URL release is pinned by the digest of its files, and its images are the upstream's choice.
fn unpinned_allowed<'a>(
    release: &Release,
    exceptions: Option<&'a std::collections::BTreeMap<String, Vec<String>>>,
) -> Option<&'a [String]> {
    match release {
        Release::Helm(helm) => Some(
            exceptions
                .and_then(|m| m.get(&helm.name))
                .map_or(&[], Vec::as_slice),
        ),
        Release::Inline(_) | Release::Unknown => Some(&[]),
        Release::Manifest(_) => None,
    }
}

/// The group, kind and scope of `doc` when it is a CRD: `true` when its objects are namespaced.
#[expect(
    clippy::disallowed_types,
    reason = "a rendered object may be of any kind"
)]
fn crd_scope(doc: &Value) -> Option<(String, String, bool)> {
    if Head::of(doc).kind != "CustomResourceDefinition" {
        return None;
    }
    let crd: CustomResourceDefinition = serde_json::from_value(doc.clone()).ok()?;
    let spec = crd.spec;
    Some((spec.group, spec.names.kind, spec.scope == "Namespaced"))
}

/// An admission webhook, which the API server calls before it stores an object.
#[expect(
    clippy::disallowed_types,
    reason = "a rendered object may be of any kind"
)]
fn is_webhook(doc: &Value) -> bool {
    matches!(
        Head::of(doc).kind.as_str(),
        "ValidatingWebhookConfiguration" | "MutatingWebhookConfiguration"
    )
}

/// `<image>@sha256:<64 hex>`, as the pattern `^[^\s]+@sha256:[a-f0-9]{64}$` of Go's RE2 reads
/// it: `\s` is only the ASCII space, tab, newline, form feed and carriage return.
pub(crate) fn pinned(image: &str) -> bool {
    image.rsplit_once("@sha256:").is_some_and(|(name, digest)| {
        !name.is_empty()
            && !image.contains([' ', '\t', '\n', '\x0c', '\r'])
            && digest.len() == 64
            && digest
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Whether `image` is `HedgeDoc`'s at a version tag, the one image a template names without a
/// digest: quay.io deletes the old digest each time `HedgeDoc` rebuilds the tag.
pub(crate) fn hedgedoc_version(image: &str) -> bool {
    image
        .strip_prefix("quay.io/hedgedoc/hedgedoc:")
        .is_some_and(|tag| {
            tag.starts_with(|c: char| c.is_ascii_digit())
                && tag.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        })
}

/// The image without its tag: `ghcr.io/a/b:1` is `ghcr.io/a/b`, and a registry port stays.
fn without_tag(image: &str) -> &str {
    match (image.rfind(':'), image.rfind('/')) {
        (Some(colon), slash) if slash.is_none_or(|s| colon > s) => {
            image.get(..colon).unwrap_or(image)
        }
        _ => image,
    }
}

/// The documents of a YAML stream, without the empty ones.
#[expect(
    clippy::disallowed_types,
    reason = "a rendered object may be of any kind, including ones no type of ours knows"
)]
pub(crate) fn documents(text: &[u8]) -> Result<Vec<Value>, String> {
    let text = std::str::from_utf8(text).map_err(|e| e.to_string())?;
    let docs: Vec<Value> = serde_saphyr::from_multiple(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for doc in docs {
        match doc {
            Value::Null => {}
            // A list, such as `kind: List`, stands for its items, as `kubectl apply` reads it.
            Value::Object(mut object) if object.get("items").is_some_and(Value::is_array) => {
                if let Some(Value::Array(items)) = object.remove("items") {
                    out.extend(items);
                }
            }
            doc @ (Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)
            | Value::Object(_)) => out.push(doc),
        }
    }
    Ok(out)
}

/// Whether `part` of a CRD, its group, lowercase kind or version, is safe as a path segment: the
/// API server takes only DNS names there, so a chart that writes `..` or `/` is refused.
fn is_path_part(part: &str) -> bool {
    !part.is_empty()
        && !part.starts_with('.')
        && part
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
}

/// Writes a kubeconform schema for each version of each CRD in `objects`, at
/// `dir/<group>/<kind>_<version>.json`, so custom resources are checked against the CRDs they
/// install with.
#[expect(
    clippy::disallowed_types,
    reason = "a rendered object may be of any kind"
)]
fn crd_schemas(objects: &[Value], dir: &Path) -> Result<(), String> {
    for doc in objects {
        if Head::of(doc).kind != "CustomResourceDefinition" {
            continue;
        }
        let crd: CustomResourceDefinition =
            CustomResourceDefinition::deserialize(doc).map_err(|e| format!("a CRD: {e}"))?;
        let spec = crd.spec;
        for version in spec.versions {
            let Some(mut schema) = version.schema.and_then(|s| s.open_api_v3_schema) else {
                continue;
            };
            for property in schema.properties.iter_mut().flat_map(|p| p.values_mut()) {
                strict(property);
            }
            let kind = spec.names.kind.to_lowercase();
            if !is_path_part(&spec.group) || !is_path_part(&kind) || !is_path_part(&version.name) {
                return Err(format!(
                    "a CRD of group {:?}, kind {:?}, version {:?}: not a DNS name",
                    spec.group, spec.names.kind, version.name
                ));
            }
            let file = dir
                .join(&spec.group)
                .join(format!("{kind}_{}.json", version.name));
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            let json = serde_json::to_vec(&schema).map_err(|e| e.to_string())?;
            fs::write(&file, json).map_err(|e| format!("{}: {e}", file.display()))?;
        }
    }
    Ok(())
}

/// Refuses unknown fields as the API server does, and writes Kubernetes' int-or-string as JSON
/// Schema.
fn strict(schema: &mut JSONSchemaProps) {
    if schema.x_kubernetes_int_or_string == Some(true) {
        schema.type_ = None;
        schema.one_of = Some(vec![
            JSONSchemaProps {
                type_: Some("string".to_owned()),
                ..JSONSchemaProps::default()
            },
            JSONSchemaProps {
                type_: Some("integer".to_owned()),
                ..JSONSchemaProps::default()
            },
        ]);
    }
    if schema.properties.as_ref().is_some_and(|p| !p.is_empty())
        && schema.additional_properties.is_none()
        && schema.x_kubernetes_preserve_unknown_fields != Some(true)
    {
        schema.additional_properties = Some(JSONSchemaPropsOrBool::Bool(false));
    }
    for property in schema.properties.iter_mut().flat_map(|p| p.values_mut()) {
        strict(property);
    }
    match &mut schema.items {
        Some(JSONSchemaPropsOrArray::Schema(item)) => strict(item),
        Some(JSONSchemaPropsOrArray::Schemas(items)) => items.iter_mut().for_each(strict),
        None => {}
    }
    if let Some(JSONSchemaPropsOrBool::Schema(extra)) = &mut schema.additional_properties {
        strict(extra);
    }
    for list in [&mut schema.all_of, &mut schema.any_of, &mut schema.one_of]
        .into_iter()
        .flatten()
    {
        list.iter_mut().for_each(strict);
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "the cases compare written schemas and documents as JSON"
    )]

    use serde_json::json;

    use super::*;

    #[test]
    fn a_failed_render_keeps_the_last_good_output_and_retry_only_updates_its_entry() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let out = root.join("render");
        let file = root.join("components/demo/component.yaml");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::create_dir(root.join("config")).unwrap();
        fs::write(
            root.join("config/lint.yaml"),
            "unpinnedImages: {}\ntemplates: {}",
        )
        .unwrap();
        fs::write(root.join("config/kubernetes.yaml"), "versions: [1.37.0]").unwrap();
        let run_on = |kubernetes: &str, data: &str| {
            fs::write(
                &file,
                format!(
                    "apiVersion: catalog.zeabur.com/v4
kind: Component
metadata: {{name: Demo, summary: Demo, locales: {{}}, license: MIT, homepage: https://example.org}}
distributions: [k3s]
kubeVersion: '>=1.34.0'
releases:
  - name: settings
    kubeVersion: '{kubernetes}'
    type: inline
    namespace: demo
    manifests: |
      apiVersion: v1
      kind: ConfigMap
      metadata: {{name: demo}}
      data: {data}
detection: {{}}
security: {{summary: Demo, locales: {{}}, podSecurity: restricted}}
"
                ),
            )
            .unwrap();
            render(root, &["demo".to_owned()], &out).unwrap()
        };
        let run = |data: &str| run_on(">=1.34.0", data);
        let good = run("{key: first}");
        assert!(good.is_empty(), "{good:?}");
        let settings = out.join("1.37.0/components/demo/settings.yaml");
        let original = fs::read(&settings).unwrap();
        let others = [
            "render-schemas/keep",
            "render-template-schemas/keep",
            "render/1.37.0/components/other/settings.yaml",
            "render/1.37.0/templates/other.yaml",
        ];
        for other in others {
            let path = root.join(other);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "keep").unwrap();
        }
        assert_ne!(run("["), []);
        assert_eq!(fs::read(&settings).unwrap(), original);
        assert!(root.join("render-failed").is_dir());
        let retry = run("{key: second}");
        assert!(retry.is_empty(), "{retry:?}");
        assert!(fs::read_to_string(&settings).unwrap().contains("second"));
        let excluded = run_on("<1.37.0", "{key: third}");
        assert!(excluded.is_empty(), "{excluded:?}");
        assert!(!settings.exists());
        for other in others {
            assert_eq!(fs::read_to_string(root.join(other)).unwrap(), "keep");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_output_directory_does_not_publish_into_another_version() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path();
        let staged = out.join("staged");
        let path = Path::new("new/templates/demo.yaml");
        fs::create_dir_all(staged.join("old/templates")).unwrap();
        fs::write(staged.join("old/templates/demo.yaml"), "replacement").unwrap();
        fs::create_dir_all(staged.join("new/templates")).unwrap();
        fs::write(staged.join(path), "new").unwrap();
        fs::create_dir_all(out.join("old/templates")).unwrap();
        let other = out.join("old/templates/demo.yaml");
        fs::write(&other, "old").unwrap();
        std::os::unix::fs::symlink(out.join("old"), out.join("new")).unwrap();
        assert!(publish(&staged, out, &["old".to_owned(), "new".to_owned()]).is_err());
        assert_eq!(fs::read_to_string(other).unwrap(), "old");
    }

    #[test]
    fn an_offline_cache_fails_on_what_it_does_not_hold() {
        let dir = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../out/test/offline"
        ));
        let cache = Cache::at(dir.to_owned(), true);
        let chart: Release = serde_json::from_value(json!({
            "type": "helm", "name": "web", "namespace": "web", "chart": "web",
            "repo": "https://charts.invalid", "version": "1.0.0",
            "chartDigest": format!("sha256:{}", "0".repeat(64)),
        }))
        .unwrap();
        let urls: Release = serde_json::from_value(json!({
            "type": "manifest", "name": "crds", "namespace": "web",
            "urls": ["https://manifests.invalid/crds.yaml"], "version": "1.0.0",
            "urlDigests": [format!("sha256:{}", "0".repeat(64))],
        }))
        .unwrap();
        for release in [chart, urls] {
            let error = cache.fetch(&release).unwrap_err();
            assert!(error.contains("not in the cache"), "{error}");
        }
        assert!(!dir.exists());
    }

    #[test]
    fn only_a_test_hook_is_left_out_of_the_architecture_check() {
        let pod = |hook: &str| json!({"kind": "Pod", "metadata": {"name": "p", "annotations": {"helm.sh/hook": hook}}});
        assert!(is_test_hook(&pod("test")));
        assert!(is_test_hook(&pod("test-success")));
        assert!(!is_test_hook(&pod("pre-upgrade")));
        assert!(!is_test_hook(
            &json!({"kind": "Pod", "metadata": {"name": "p"}})
        ));
    }

    #[test]
    fn a_crd_whose_group_is_not_a_dns_name_writes_no_schema() {
        let dir = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../out/test/crd-group"
        ));
        let crd = b"apiVersion: apiextensions.k8s.io/v1\nkind: CustomResourceDefinition\nspec:\n  \
            group: ../../escape\n  names: {kind: Thing}\n  versions:\n    - name: v1\n      \
            schema:\n        openAPIV3Schema: {type: object}\n";
        assert!(crd_schemas(&documents(crd).unwrap(), dir).is_err());
        assert!(!dir.join("../../escape").exists() && !dir.exists());
    }

    #[test]
    fn a_crd_schema_refuses_unknown_fields_and_takes_int_or_string() {
        let mut schema: JSONSchemaProps = serde_json::from_value(json!({
            "type": "object",
            "properties": {
                "port": {"x-kubernetes-int-or-string": true},
                "list": {"type": "array", "items": {"type": "object", "properties": {"a": {"type": "string"}}}},
                "open": {
                    "type": "object",
                    "x-kubernetes-preserve-unknown-fields": true,
                    "properties": {"a": {"type": "string"}},
                },
            },
        }))
        .unwrap();
        for property in schema.properties.iter_mut().flat_map(|p| p.values_mut()) {
            strict(property);
        }
        let got = serde_json::to_value(&schema).unwrap();
        assert_eq!(
            got["properties"]["port"]["oneOf"],
            json!([{"type": "string"}, {"type": "integer"}])
        );
        assert_eq!(got["properties"]["port"].get("type"), None);
        assert_eq!(
            got["properties"]["list"]["items"]["additionalProperties"],
            json!(false)
        );
        assert_eq!(got["properties"]["open"].get("additionalProperties"), None);
        // The top level stays open: kubeconform checks apiVersion, kind and metadata there.
        assert_eq!(got.get("additionalProperties"), None);
    }

    /// Examples of accepted and rejected digest-pinned image references.
    #[test]
    fn a_pinned_image_is_what_the_go_pattern_matches() {
        let digest = "a".repeat(64);
        for (image, want) in [
            (format!("example.test/app@sha256:{digest}"), true),
            (format!("example.test/app:1@sha256:{digest}"), true),
            (format!("a@sha256:x@sha256:{digest}"), true),
            (format!("a\u{b}b@sha256:{digest}"), true),
            (format!("a\u{a0}b@sha256:{digest}"), true),
            (format!("@sha256:{digest}"), false),
            (format!("a b@sha256:{digest}"), false),
            (format!("a\tb@sha256:{digest}"), false),
            (format!("a@sha256:{digest}0"), false),
            (format!("a@sha256:{}", "A".repeat(64)), false),
            ("example.test/app:latest".to_owned(), false),
            (String::new(), false),
        ] {
            assert_eq!(pinned(&image), want, "{image:?}");
        }
    }

    #[test]
    fn an_image_needs_a_digest_unless_the_release_allows_it() {
        let digest = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let text = format!(
            "kind: Deployment
metadata: {{name: op}}
spec:
  template:
    spec:
      initContainers:
        - {{name: init, image: 'ghcr.io/a/init:1.0@sha256:{digest}'}}
      containers:
        - {{name: op, image: 'ghcr.io/a/op:1.0'}}
        - {{name: sidecar, image: 'ghcr.io/a/sidecar:1.0'}}
---
kind: CronJob
metadata: {{name: clean}}
spec:
  jobTemplate:
    spec:
      template:
        spec:
          containers:
            - {{name: clean, image: 'localhost:5000/clean:2'}}
---
kind: Pod
metadata:
  name: test-connection
  annotations: {{helm.sh/hook: test}}
spec:
  containers:
    - {{name: wget, image: busybox}}
"
        );
        let docs = documents(text.as_bytes()).unwrap();
        let allowed = ["ghcr.io/a/sidecar".to_owned()];
        let on = Rendering {
            release: "op".to_owned(),
            version: "1.33.0".to_owned(),
        };
        let object = |kind: &str, name: &str| ObjectName {
            kind: kind.to_owned(),
            name: name.to_owned(),
        };
        let unpinned =
            |object: ObjectName, container: &str, image: &str| RenderProblem::UnpinnedImage {
                on: on.clone(),
                object,
                container: container.to_owned(),
                image: image.to_owned(),
            };
        assert_eq!(
            refusals(&on, PodSecurity::Privileged, Some(&allowed), &docs),
            [
                unpinned(object("Deployment", "op"), "op", "ghcr.io/a/op:1.0"),
                unpinned(
                    object("CronJob", "clean"),
                    "clean",
                    "localhost:5000/clean:2"
                ),
            ]
        );
        assert_eq!(refusals(&on, PodSecurity::Privileged, None, &docs), []);
        let restricted = refusals(&on, PodSecurity::Restricted, None, &docs);
        let objects: Vec<_> = restricted
            .iter()
            .filter_map(|p| {
                if let RenderProblem::PodSecurity { object, .. } = p {
                    Some(object.clone())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(restricted.len(), objects.len(), "{restricted:?}");
        assert_eq!(
            objects,
            [object("Deployment", "op"), object("CronJob", "clean")]
        );
    }

    #[test]
    fn an_image_catalog_pins_each_image() {
        let text = format!(
            "apiVersion: postgresql.cnpg.io/v1\nkind: ClusterImageCatalog\nmetadata: {{name: pg}}\n\
             spec:\n  images:\n    - {{major: 17, image: 'ghcr.io/a/pg:17.1@sha256:{}'}}\n    \
             - {{major: 18, image: 'ghcr.io/a/pg:18.1'}}\n",
            "0".repeat(64)
        );
        let docs = documents(text.as_bytes()).unwrap();
        let on = Rendering {
            release: "catalog".to_owned(),
            version: "1.33.0".to_owned(),
        };
        let want = RenderProblem::UnpinnedImage {
            on: on.clone(),
            object: ObjectName {
                kind: "ClusterImageCatalog".to_owned(),
                name: "pg".to_owned(),
            },
            container: "major 18".to_owned(),
            image: "ghcr.io/a/pg:18.1".to_owned(),
        };
        assert_eq!(
            refusals(&on, PodSecurity::Privileged, Some(&[]), &docs),
            [want]
        );
    }

    #[test]
    fn a_stream_has_its_documents_without_the_empty_ones() {
        let docs = documents(b"# Source: a\n---\nkind: A\n---\n---\nkind: B\n").unwrap();
        assert_eq!(docs, [json!({"kind": "A"}), json!({"kind": "B"})]);
    }

    #[test]
    fn a_list_stands_for_its_items() {
        let text = "apiVersion: v1\nkind: List\nitems:\n  - {apiVersion: apps/v1, kind: Deployment, \
                    metadata: {name: op}, spec: {template: {spec: {containers: \
                    [{name: op, image: 'ghcr.io/a/op:1.0'}]}}}}\n";
        let docs = documents(text.as_bytes()).unwrap();
        assert_eq!(docs[0]["kind"], "Deployment");
        let on = Rendering {
            release: "op".to_owned(),
            version: "1.33.0".to_owned(),
        };
        let want = RenderProblem::UnpinnedImage {
            on: on.clone(),
            object: ObjectName {
                kind: "Deployment".to_owned(),
                name: "op".to_owned(),
            },
            container: "op".to_owned(),
            image: "ghcr.io/a/op:1.0".to_owned(),
        };
        assert_eq!(
            refusals(&on, PodSecurity::Privileged, Some(&[]), &docs),
            [want]
        );
    }

    #[test]
    fn a_refused_component_names_the_object_and_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("render");
        let schemas = dir.path().join("schemas");
        let kubernetes = dir.path().join("kubernetes");
        fs::create_dir_all(kubernetes.join("v1.37.0-standalone-strict")).unwrap();
        fs::create_dir_all(schemas.join("example.com")).unwrap();
        fs::create_dir_all(out.join("1.37.0/components")).unwrap();
        fs::write(
            schemas.join("example.com/widget_v1.json"),
            json!({"type": "object", "properties": {"size": {"type": "integer"}}}).to_string(),
        )
        .unwrap();
        fs::write(
            kubernetes.join("v1.37.0-standalone-strict/configmap-v1.json"),
            json!({
                "type": "object",
                "properties": {"apiVersion": {}, "kind": {}, "metadata": {}, "data": {}},
                "additionalProperties": false
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            out.join("1.37.0/components/widget.yaml"),
            "apiVersion: example.com/v1\nkind: Widget\nmetadata: {name: web}\nsize: big\n---\n\
             apiVersion: v1\nkind: ConfigMap\nmetadata: {name: settings}\ndate: {}\n",
        )
        .unwrap();
        let problems = check_components(&["1.37.0".to_owned()], &out, &schemas, &kubernetes);
        let said = problems.iter().map(ToString::to_string).collect::<String>();
        assert!(said.contains("Widget web is invalid"), "{said}");
        assert!(said.contains("got string, want integer"), "{said}");
        assert!(said.contains("ConfigMap settings is invalid"), "{said}");
        assert!(said.contains("'date' not allowed"), "{said}");
    }

    #[test]
    fn a_version_without_schemas_says_what_to_change() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("v1.36.0-standalone-strict")).unwrap();
        let versions = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(has_versions(dir.path(), &versions(&["1.36.0"])), Ok(()));
        let error = has_versions(dir.path(), &versions(&["1.36.0", "1.37.0"])).unwrap_err();
        assert!(error.contains("Kubernetes 1.37.0"), "{error}");
        assert!(error.contains("kubernetes-schemas in flake.nix"), "{error}");
    }

    #[test]
    fn a_digest_must_match() {
        let empty = "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(check_digest("x", b"", empty), Ok(()));
        assert!(check_digest("x", b"a", empty).is_err());
    }
}
