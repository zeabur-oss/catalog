//! What the API server refuses to update: each release applied for real from the base's render,
//! then sent from this one with `--dry-run=server`. The dry run already sent every render to an
//! empty API server, so a refusal here comes from updating one render to the other.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use zeabur_catalog_format::Catalog;
use zeabur_catalog_format::component::default_accounts;
use zeabur_catalog_format::problem::{DryRunProblem, FieldPath, Problem};

use super::server::{Kubectl, tail};
use super::{Doc, by_namespace, docs, minor};

/// A release the API server refused to update, and what kubectl printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    /// The component.
    pub(crate) component: String,
    /// The release.
    pub(crate) release: String,
    /// What kubectl printed.
    pub(crate) output: String,
}

/// A release of a component: its name and namespace.
type ReleaseName<'a> = (&'a str, &'a str);

/// Compares the renders in `dir` with the base's, and returns a problem for each refusal that
/// [`judge`] keeps.
pub(crate) fn check(
    root: &Path,
    catalog: &Catalog,
    dir: &Path,
    kubectl: &Kubectl,
) -> Result<Vec<Problem>, String> {
    let Some((sha, base)) = render_base(root)? else {
        return Ok(Vec::new());
    };
    let version = dir
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or_else(|| format!("missing version in {}", dir.display()))?;
    let rendered = base.path().join("render");
    let mut matches = Vec::new();
    let io = |e| format!("{}: {e}", rendered.display());
    for entry in fs::read_dir(&rendered).map_err(io)? {
        let entry = entry.map_err(io)?;
        if minor(&entry.file_name().to_string_lossy()) == minor(version) {
            matches.push(entry.path());
        }
    }
    let [base_dir] = matches.as_slice() else {
        return Err(format!(
            "expected one base render for Kubernetes {}",
            minor(version)
        ));
    };
    // Older bases render this profile into single-node.
    let mut from = base_dir.join("components");
    if !from.try_exists().map_err(io)? {
        from = base_dir.join("single-node");
    }
    if !from.is_dir() {
        return Err(format!("missing base components in {}", base_dir.display()));
    }
    let mut found = Vec::new();
    for (id, component) in &catalog.components {
        let accounts = default_accounts(component);
        let releases: Vec<ReleaseName<'_>> = accounts
            .iter()
            .chain(&component.releases)
            .filter(|r| crate::render::installs_on(r, version))
            .filter_map(|r| Some((r.name()?, r.namespace()?)))
            .collect();
        for (release, output) in refused(id, &releases, &from, &dir.join("components"), kubectl)? {
            found.push(Refusal {
                component: id.clone(),
                release,
                output,
            });
        }
    }
    let major = marks_breaking_change(root, &sha)?;
    Ok(judge(found, major))
}

/// A problem for each refusal. A refusal passes when the pull request marks a breaking change,
/// whose message says how to migrate.
pub(crate) fn judge(found: Vec<Refusal>, major: bool) -> Vec<Problem> {
    let mut out = Vec::new();
    for refusal in found {
        if major {
            crate::output::info(&format!(
                "intended break: {} release {}",
                refusal.component, refusal.release
            ));
            continue;
        }
        let kind = DryRunProblem::Upgrade {
            release: refusal.release,
            output: refusal.output,
        };
        out.push(Problem {
            file: Path::new("components")
                .join(&refusal.component)
                .join("component.yaml"),
            at: FieldPath::root(),
            kind: kind.into(),
        });
    }
    out
}

/// Renders the merge-base of `HEAD` and the base branch, `$CATALOG_BASE` or `origin/main`, with
/// its own `zeabur-catalog render` into a fresh directory. It returns the merge-base and the
/// directory, or nothing when `HEAD` is the merge-base or there is none.
///
/// It renders without the Kubernetes schemas: the base passed that check, and the schemas of this
/// checkout may no longer have the oldest Kubernetes version of the base.
fn render_base(root: &Path) -> Result<Option<(String, tempfile::TempDir)>, String> {
    let reference = std::env::var("CATALOG_BASE").unwrap_or_else(|_| "origin/main".to_owned());
    if !is_ref_name(&reference) {
        return Err(format!(
            "CATALOG_BASE {reference:?} is not a branch or commit name"
        ));
    }
    let Ok(sha) = git(root, &["merge-base", "HEAD", &reference]) else {
        crate::output::info(&format!(
            "no base to upgrade from: no merge-base with {reference}"
        ));
        return Ok(None);
    };
    if sha == git(root, &["rev-parse", "HEAD"])? {
        return Ok(None);
    }
    let parent = std::path::absolute(root.join("out")).map_err(|e| e.to_string())?;
    let out = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let src = out.path().join("src");
    fs::create_dir_all(&src).map_err(|e| format!("{}: {e}", src.display()))?;
    let archive = Command::new("git")
        .args(["archive", &sha])
        .current_dir(root)
        .output()
        .map_err(|e| format!("git archive: {e}"))?;
    if !archive.status.success() {
        return Err(format!(
            "git archive {sha}: {}",
            String::from_utf8_lossy(&archive.stderr).trim()
        ));
    }
    let mut extract = Command::new("tar");
    extract.arg("-x").arg("-C").arg(&src);
    run_with_input(&mut extract, &archive.stdout)?;
    crate::output::info(&format!("rendering the base {sha}"));
    let rendered = Command::new("cargo")
        .args([
            "run",
            "--locked",
            "-q",
            "-p",
            "zeabur-catalog",
            "--",
            "render",
            "--out",
        ])
        .arg(out.path().join("render"))
        .env_remove(crate::render::KUBERNETES_SCHEMAS)
        .current_dir(&src)
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    if !rendered.status.success() {
        let log = String::from_utf8_lossy(&rendered.stderr);
        return Err(format!("render {sha}: {}", tail(&log, 20)));
    }
    Ok(Some((sha, out)))
}

fn run_with_input(cmd: &mut Command, input: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    let mut child = cmd
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", cmd.get_program().display()))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input).map_err(|e| e.to_string())?;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{}: {status}", cmd.get_program().display()))
    }
}

/// Whether `name` is a plain ref or commit name that git can't read as an option: ASCII letters,
/// digits, `.`, `_`, `-` and `/`, not starting with `-`.
fn is_ref_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
}

/// `git <args>` in `dir`, its output trimmed.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Whether a commit of `HEAD` since `base` marks a breaking change, as [Conventional Commits]
/// does: a `!` before the `:` of the subject, or a `BREAKING CHANGE:` footer.
///
/// [Conventional Commits]: https://www.conventionalcommits.org/en/v1.0.0/#specification
pub(crate) fn marks_breaking_change(dir: &Path, base: &str) -> Result<bool, String> {
    let range = format!("{base}..HEAD");
    let log = git(dir, &["log", "--format=%B%x00", &range])?;
    Ok(log.split('\0').any(|message| {
        let mut lines = message.trim_start().lines();
        let subject = lines.next().unwrap_or_default();
        subject
            .split_once(':')
            .is_some_and(|(kind, _)| kind.ends_with('!'))
            || lines.any(|l| l.starts_with("BREAKING CHANGE:") || l.starts_with("BREAKING-CHANGE:"))
    }))
}

/// Applies each release of the component `id` under `from`, then sends the same release under
/// `to` with `--dry-run=server`, and returns kubectl's output for each release the API server
/// refuses to update. A renamed release can still update objects from the old file.
/// When the CRDs differ, `from`'s are installed before `from`'s objects and `to`'s
/// after them, as in an upgrade. An object that does not apply against its own CRDs is an
/// error, not a refusal. The applied objects are removed again.
pub(crate) fn refused(
    id: &str,
    releases: &[ReleaseName<'_>],
    from: &Path,
    to: &Path,
    kubectl: &Kubectl,
) -> Result<Vec<(String, String)>, String> {
    let mut applied = Vec::new();
    let result = refused_into(id, releases, from, to, kubectl, &mut applied);
    for (namespace, text) in applied.iter().rev() {
        let n = ["-n", namespace.as_str()];
        let delete = [
            &["delete", "--wait=false", "--ignore-not-found"][..],
            &n,
            &["-f", "-"],
        ];
        // The API server has no controller to clear finalizers, so this clears them.
        let patch = [
            &[
                "patch",
                "--type=merge",
                "-p",
                r#"{"metadata":{"finalizers":null}}"#,
            ][..],
            &n,
            &["-f", "-"],
        ];
        for args in [delete.concat(), patch.concat()] {
            // A leftover object only slows the next comparison, so a failure here is not one.
            let _done: Result<String, _> = kubectl.run(text.as_bytes(), &args);
        }
    }
    result
}

struct Change {
    old: Vec<Doc>,
    new: Vec<Doc>,
}

/// Compare objects in any order, but keep the manifest order for apply.
fn change(from: &Path, to: &Path, name: &str, namespace: &str) -> Result<Option<Change>, String> {
    let file = format!("{name}.yaml");
    let path = to.join(&file);
    let after = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let base = from.join(&file);
    let before = match fs::read(&base) {
        Ok(bytes) if bytes == after => return Ok(None),
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", base.display())),
    };
    let new = docs(&after, namespace).map_err(|e| format!("{}: {e}", path.display()))?;
    let old = if let Some(bytes) = before {
        docs(&bytes, namespace).map_err(|e| format!("{}: {e}", base.display()))?
    } else {
        renamed(from, to, namespace, &new)?
    };
    if old.is_empty() || contents(&old) == contents(&new) {
        return Ok(None);
    }
    Ok(Some(Change { old, new }))
}

fn contents(objects: &[Doc]) -> Vec<&str> {
    let mut texts: Vec<_> = objects
        .iter()
        .filter(|d| !d.hook)
        .map(|d| d.text.as_str())
        .collect();
    texts.sort_unstable();
    texts
}

/// Objects that moved from a removed file to the new release.
fn renamed(from: &Path, to: &Path, namespace: &str, new: &[Doc]) -> Result<Vec<Doc>, String> {
    let mut old = Vec::new();
    let targets: std::collections::BTreeSet<_> = new
        .iter()
        .filter(|d| !d.hook && !d.name.is_empty())
        .map(Doc::identity)
        .collect();
    let entries = match fs::read_dir(from) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(old),
        Err(e) => return Err(format!("{}: {e}", from.display())),
    };
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", from.display()))?;
        let path = entry.path();
        let current = to.join(entry.file_name());
        if path.extension().is_none_or(|ext| ext != "yaml")
            || current
                .try_exists()
                .map_err(|e| format!("{}: {e}", current.display()))?
        {
            continue;
        }
        let data = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let previous = docs(&data, namespace).map_err(|e| format!("{}: {e}", path.display()))?;
        old.extend(
            previous
                .into_iter()
                .filter(|doc| !doc.hook && targets.contains(&doc.identity())),
        );
    }
    Ok(old)
}

fn refused_into(
    id: &str,
    releases: &[ReleaseName<'_>],
    from: &Path,
    to: &Path,
    kubectl: &Kubectl,
    applied: &mut Vec<(String, String)>,
) -> Result<Vec<(String, String)>, String> {
    let mut found: Vec<(String, String)> = Vec::new();
    for &(name, namespace) in releases {
        let Some(Change { old, new }) = change(&from.join(id), &to.join(id), name, namespace)?
        else {
            continue;
        };
        let (old_crds, new_crds) = (Crds::of(&old), Crds::of(&new));
        let changed = old_crds.text != new_crds.text;
        if changed {
            old_crds
                .reset(&new_crds.names, kubectl)
                .map_err(|e| format!("{name}: base CRDs: {e}"))?;
        }
        for (ns, text) in updatable(&old) {
            let namespace = namespace_object(&ns);
            kubectl
                .text(namespace.as_bytes(), &["apply", "-f", "-"])
                .map_err(|e| format!("namespace {ns}: {e}"))?;
            applied.push((ns.clone(), text.clone()));
            kubectl
                .text(
                    text.as_bytes(),
                    &[
                        "apply",
                        "--server-side",
                        "--force-conflicts",
                        "--field-manager=catalog",
                        "-n",
                        &ns,
                        "-f",
                        "-",
                    ],
                )
                .map_err(|e| format!("apply {name}: {e}"))?;
        }
        if changed {
            new_crds
                .install(kubectl)
                .map_err(|e| format!("{name}: new CRDs: {e}"))?;
        }
        for (ns, text) in updatable(&new) {
            if let Some(output) = dry_run_update(&ns, &text, changed, kubectl) {
                match found.iter_mut().find(|(r, _)| r == name) {
                    Some((_, all)) => all.push_str(&output),
                    None => found.push((name.to_owned(), output)),
                }
            }
        }
    }
    Ok(found)
}

/// The CRDs of a rendered release.
struct Crds {
    names: Vec<String>,
    text: String,
}

impl Crds {
    fn of(docs: &[Doc]) -> Self {
        let mut crds: Vec<_> = docs
            .iter()
            .filter(|d| d.kind == "CustomResourceDefinition")
            .collect();
        crds.sort_by_key(|d| &d.name);
        Self {
            names: crds.iter().map(|d| d.name.clone()).collect(),
            text: super::stream(crds.iter().map(|d| d.text.as_str())),
        }
    }

    /// Deletes the CRDs under their names and under `other`, with their objects, and installs
    /// these, so none is left from the version before.
    fn reset(&self, other: &[String], kubectl: &Kubectl) -> Result<(), String> {
        let gone: Vec<&str> = self.names.iter().chain(other).map(String::as_str).collect();
        if !gone.is_empty() {
            let args = [
                &["delete", "crd", "--ignore-not-found", "--timeout=2m"][..],
                &gone,
            ]
            .concat();
            kubectl.text(&[], &args)?;
        }
        self.install(kubectl)
    }

    /// Applies the CRDs over the ones in the API server, as an upgrade does, and keeps the
    /// objects they hold.
    fn install(&self, kubectl: &Kubectl) -> Result<(), String> {
        if self.names.is_empty() {
            return Ok(());
        }
        kubectl.text(
            self.text.as_bytes(),
            &[
                "apply",
                "--server-side",
                "--force-conflicts",
                "--field-manager=catalog",
                "-f",
                "-",
            ],
        )?;
        let crds: Vec<String> = self.names.iter().map(|n| format!("crd/{n}")).collect();
        let args = [
            &["wait", "--for=condition=Established", "--timeout=2m"][..],
            &crds.iter().map(String::as_str).collect::<Vec<_>>(),
        ]
        .concat();
        kubectl.text(&[], &args).map(drop)
    }
}

/// Sends the new objects of one namespace over the stored ones, and returns what kubectl printed
/// when the API server refuses them. The API server serves an updated CRD's schema a moment after
/// the update, so with new CRDs a "not declared in schema" error is tried again for a few seconds
/// before it counts.
fn dry_run_update(
    namespace: &str,
    text: &str,
    new_crds: bool,
    kubectl: &Kubectl,
) -> Option<String> {
    let args = [
        "apply",
        "--server-side",
        "--force-conflicts",
        "--dry-run=server",
        "--field-manager=catalog",
        "-n",
        namespace,
        "-f",
        "-",
    ];
    let mut last = None;
    for _ in 0..10 {
        match kubectl.run(text.as_bytes(), &args) {
            Ok(_) => return None,
            Err(failed) if new_crds && failed.stderr.contains("not declared in schema") => {
                last = Some(failed.stderr);
                std::thread::sleep(Duration::from_secs(1));
            }
            Err(failed) => return Some(failed.stderr),
        }
    }
    last
}

/// A rendered release's objects by namespace, without what an upgrade never updates in place:
/// CRDs and Namespaces (the dry run installed them), webhook configurations and `APIService`s
/// (nothing serves them here), and Helm hooks (Helm creates them again on every upgrade).
fn updatable(docs: &[Doc]) -> std::collections::BTreeMap<String, String> {
    by_namespace(docs.iter().filter(|d| {
        !d.hook
            && !matches!(
                d.kind.as_str(),
                "CustomResourceDefinition"
                    | "Namespace"
                    | "ValidatingWebhookConfiguration"
                    | "MutatingWebhookConfiguration"
                    | "APIService"
            )
    }))
}

/// The `Namespace` named `name`, as JSON.
fn namespace_object(name: &str) -> String {
    serde_json::json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": name}})
        .to_string()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use zeabur_catalog_format::problem::{DryRunProblem, ProblemKind};

    use super::super::server::ApiServer;
    use super::{Refusal, judge, marks_breaking_change, refused};

    const TEST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/test/refusals");

    /// Release db of component x/y: a StatefulSet whose claim size is SIZE, which Kubernetes
    /// cannot change in place; a Deployment whose image is IMAGE, which it can; and a Helm hook
    /// Job with image IMAGE, whose pod template cannot change but which Helm creates again on
    /// every upgrade.
    const DB: &str = "apiVersion: apps/v1
kind: StatefulSet
metadata: {name: db}
spec:
  serviceName: db
  selector: {matchLabels: {app: db}}
  template:
    metadata: {labels: {app: db}}
    spec:
      containers: [{name: db, image: \"postgres:IMAGE\"}]
  volumeClaimTemplates:
    - metadata: {name: data}
      spec:
        accessModes: [ReadWriteOnce]
        resources: {requests: {storage: SIZE}}
---
apiVersion: apps/v1
kind: Deployment
metadata: {name: web}
spec:
  selector: {matchLabels: {app: web}}
  template:
    metadata: {labels: {app: web}}
    spec:
      containers: [{name: web, image: \"nginx:IMAGE\"}]
---
apiVersion: batch/v1
kind: Job
metadata:
  name: migrate
  annotations: {helm.sh/hook: pre-upgrade}
spec:
  template:
    spec:
      restartPolicy: Never
      containers: [{name: migrate, image: \"postgres:IMAGE\"}]
";

    /// A CRD of kind Widget with one spec field, FIELD, and a Widget that sets it to VALUE.
    const WIDGETS: &str = "apiVersion: apiextensions.k8s.io/v1
kind: CustomResourceDefinition
metadata: {name: widgets.example.test}
spec:
  group: example.test
  scope: Namespaced
  names: {kind: Widget, plural: widgets, singular: widget}
  versions:
    - name: v1
      served: true
      storage: true
      schema:
        openAPIV3Schema:
          type: object
          properties:
            spec:
              type: object
              properties:
                FIELD: {type: string RULE}
---
apiVersion: example.test/v1
kind: Widget
metadata: {name: one}
spec: {SET: VALUE}
";

    /// Writes `text` as release `release` of component `id` into a new render directory `name`.
    fn write(name: &str, id: &str, release: &str, text: &str) -> PathBuf {
        let dir = Path::new(TEST).join(name);
        fs::create_dir_all(dir.join(id)).unwrap();
        fs::write(dir.join(id).join(format!("{release}.yaml")), text).unwrap();
        dir
    }

    fn db(name: &str, image: &str, size: &str) -> PathBuf {
        let text = DB.replace("IMAGE", image).replace("SIZE", size);
        write(name, "x-y", "db", &text)
    }

    fn widgets(name: &str, field: &str, set: &str, value: &str, rule: bool) -> PathBuf {
        let rule = if rule {
            ", x-kubernetes-validations: [{rule: self == oldSelf, message: fixed is immutable}]"
        } else {
            ""
        };
        let text = WIDGETS
            .replace("FIELD", field)
            .replace("RULE", rule)
            .replace("SET", set)
            .replace("VALUE", value);
        write(name, "x-z", "w", &text)
    }

    #[test]
    fn a_renamed_release_still_updates_the_same_stateful_set() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from");
        let to = dir.path().join("to");
        fs::create_dir(&from).unwrap();
        fs::create_dir(&to).unwrap();
        fs::write(from.join("db.yaml"), DB.replace("SIZE", "1Gi")).unwrap();
        fs::write(
            from.join("other.yaml"),
            DB.replace("apps/v1", "other.example/v1")
                .replace("SIZE", "3Gi"),
        )
        .unwrap();
        let after = DB.replace("SIZE", "2Gi");
        let mut docs = after.trim().split("\n---\n").collect::<Vec<_>>();
        docs.reverse();
        fs::write(to.join("renamed.yaml"), docs.join("\n---\n")).unwrap();
        let super::Change { old, new } =
            super::change(&from, &to, "renamed", "db").unwrap().unwrap();
        assert!(super::updatable(&old)["db"].contains("1Gi"));
        assert!(!super::updatable(&old)["db"].contains("3Gi"));
        assert!(super::updatable(&new)["db"].contains("2Gi"));
    }

    #[test]
    fn reordering_objects_does_not_change_a_release() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from");
        let to = dir.path().join("to");
        fs::create_dir(&from).unwrap();
        fs::create_dir(&to).unwrap();
        fs::write(from.join("db.yaml"), DB).unwrap();
        let mut docs = DB.trim().split("\n---\n").collect::<Vec<_>>();
        docs.reverse();
        fs::write(to.join("db.yaml"), docs.join("\n---\n")).unwrap();
        assert!(super::change(&from, &to, "db", "db").unwrap().is_none());
    }

    /// An API server, or nothing outside the dev shell.
    fn server(name: &str) -> Option<ApiServer> {
        let found = Command::new("kube-apiserver").arg("--version").output();
        if !found.is_ok_and(|o| o.status.success()) {
            return None;
        }
        Some(ApiServer::start(&Path::new(TEST).join(name)).unwrap())
    }

    /// The API server refuses a StatefulSet whose `volumeClaimTemplates` change, and takes a
    /// render that changes only what updates in place or is a Helm hook, and one that renders
    /// the same.
    #[test]
    fn an_update_the_api_server_refuses_names_its_object() {
        let Some(server) = server("apiserver-db") else {
            return;
        };
        let k = &server.kubectl;
        let releases = [("db", "db")];
        let installed = db("db-17", "17", "1Gi");
        let found = refused("x-y", &releases, &installed, &db("db-18-2", "18", "2Gi"), k).unwrap();
        let [(release, output)] = found.as_slice() else {
            panic!("want one refusal, got {found:?}");
        };
        assert_eq!(release, "db");
        assert!(
            output.contains(r#"StatefulSet "db" is invalid"#),
            "{output}"
        );
        assert!(!output.contains("Deployment"), "{output}");
        let renamed = write(
            "db-moved",
            "x-y",
            "storage",
            &DB.replace("SIZE", "2Gi").replace("IMAGE", "18"),
        );
        let found = refused("x-y", &[("storage", "db")], &installed, &renamed, k).unwrap();
        assert!(
            found.iter().any(|(release, error)| release == "storage"
                && error.contains(r#"StatefulSet "db" is invalid"#)),
            "{found:?}"
        );
        let found = refused("x-y", &releases, &installed, &db("db-18-1", "18", "1Gi"), k).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let found = refused("x-y", &releases, &installed, &installed, k).unwrap();
        assert!(found.is_empty(), "{found:?}");
    }

    /// An upgrade starts from the base's CRDs with the base's objects stored, then applies the
    /// new CRDs and sends the new objects over them.
    #[test]
    fn an_upgrade_applies_the_new_crds_over_the_stored_objects() {
        let Some(server) = server("apiserver-crds") else {
            return;
        };
        let k = &server.kubectl;
        let releases = [("w", "w")];
        // A CRD that drops a field and an object that stops setting it pass.
        let from = widgets("planner", "planner", "planner", "a", false);
        let to = widgets("railpack", "railpack", "railpack", "a", false);
        let found = refused("x-z", &releases, &from, &to, k).unwrap();
        assert!(found.is_empty(), "{found:?}");
        // Only the new CRD has the rule, and the base's object is still stored when it arrives.
        let from = widgets("fixed-a", "fixed", "fixed", "a", false);
        let to = widgets("fixed-b", "fixed", "fixed", "b", true);
        let found = refused("x-z", &releases, &from, &to, k).unwrap();
        assert!(
            found
                .iter()
                .any(|(r, o)| r == "w" && o.contains("fixed is immutable")),
            "{found:?}"
        );
        // A base object that does not apply against its own CRD is an error.
        let broken = widgets("broken", "planner", "other", "a", false);
        assert!(refused("x-z", &releases, &broken, &to, k).is_err());
    }

    /// An upgrade refusal passes only when the pull request marks a breaking change.
    #[test]
    fn an_upgrade_passes_only_with_a_breaking_change() {
        let output = r#"The StatefulSet "zot" is invalid: spec: Forbidden"#.to_owned();
        let upgrade = Refusal {
            component: "zeabur-builder".to_owned(),
            release: "zot".to_owned(),
            output: output.clone(),
        };
        let file = Path::new("components/zeabur-builder/component.yaml");
        let [found] = judge(vec![upgrade.clone()], false).try_into().unwrap();
        assert_eq!(found.file, file);
        assert!(found.at.is_empty());
        assert!(matches!(
            found.kind,
            ProblemKind::DryRun(DryRunProblem::Upgrade { release, output: o })
                if release == "zot" && o == output
        ));
        assert_eq!(judge(vec![upgrade], true).len(), 0);
    }

    /// A repository whose one commit marks a breaking change, and the commit.
    fn repo(name: &str) -> (PathBuf, String) {
        let dir = Path::new(TEST).join(name);
        if dir.exists() {
            fs::remove_dir_all(&dir).unwrap();
        }
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        commit(&dir, "feat!: base");
        let base = git(&dir, &["rev-parse", "HEAD"]);
        (dir, base)
    }

    #[test]
    fn a_base_that_reads_as_an_option_is_refused() {
        assert!(super::is_ref_name("origin/main"));
        assert!(super::is_ref_name("56e427a7"));
        assert!(!super::is_ref_name("--output=x"));
        assert!(!super::is_ref_name("main;rm"));
        assert!(!super::is_ref_name(""));
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn commit(dir: &Path, message: &str) {
        git(dir, &["commit", "-q", "--allow-empty", "-m", message]);
    }

    #[test]
    fn a_breaking_change_counts_only_in_the_pull_request() {
        let (dir, base) = repo("bang");
        commit(&dir, "feat(format)!: remove a field");
        assert!(marks_breaking_change(&dir, &base).unwrap());
        let (dir, base) = repo("footer");
        commit(
            &dir,
            "fix: move the volume\n\nBREAKING CHANGE: delete the StatefulSet first.",
        );
        assert!(marks_breaking_change(&dir, &base).unwrap());
        let (dir, base) = repo("none");
        commit(
            &dir,
            "fix: keep the volume\n\nNo BREAKING CHANGE: here, and no feat!: either.",
        );
        commit(&dir, "docs: say why");
        assert!(!marks_breaking_change(&dir, &base).unwrap());
        let (dir, base) = repo("empty");
        assert!(!marks_breaking_change(&dir, &base).unwrap());
    }
}
