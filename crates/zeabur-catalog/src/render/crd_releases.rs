//! A chart keeps CRDs in `crds/`, and Helm never upgrades them. The component then lists the CRDs
//! of the chart's version in the manifest release `<chart>-crds` before the chart. This module
//! finds the objects of the chart's `crds/` in `helm template --include-crds` and compares them
//! with that release.

use std::collections::BTreeMap;

#[expect(
    clippy::disallowed_types,
    reason = "a CRD is an object whose schema has any shape"
)]
use serde_json::Value;
use zeabur_catalog_format::component::Release;
use zeabur_catalog_format::problem::{FieldPath, Problems, RenderProblem};

use super::documents;

/// The documents of `output`, the text of `helm template --include-crds`, that Helm took from a
/// `crds/` directory: those of the chart and of its enabled subcharts.
#[expect(
    clippy::disallowed_types,
    reason = "a CRD is an object whose schema has any shape"
)]
pub(super) fn crds_of(output: &[u8]) -> Result<Vec<Value>, String> {
    let text = std::str::from_utf8(output).map_err(|e| e.to_string())?;
    // A file of `crds/` is copied as it is, so it may start with `---` or hold several documents:
    // the `# Source:` line before it names every document up to the next one.
    let mut from_crds = false;
    let mut chunks = vec![(false, String::new())];
    for line in text.lines() {
        if line == "---" {
            chunks.push((from_crds, String::new()));
            continue;
        }
        if let Some(source) = line.strip_prefix("# Source: ") {
            from_crds = from_crds_dir(source);
            if let Some(chunk) = chunks.last_mut() {
                chunk.0 = from_crds;
            }
        }
        if let Some(chunk) = chunks.last_mut() {
            chunk.1.push_str(line);
            chunk.1.push('\n');
        }
    }
    let mut found = Vec::new();
    for (_, chunk) in chunks.into_iter().filter(|(from_crds, _)| *from_crds) {
        found.extend(documents(chunk.as_bytes())?);
    }
    Ok(found)
}

/// Whether the `# Source:` path of a rendered document, `<chart>/charts/<subchart>/.../<file>`,
/// names a file in the `crds/` directory of the chart or of a subchart, not a template of a
/// subchart that is named `crds`.
fn from_crds_dir(source: &str) -> bool {
    let parts: Vec<&str> = source.trim().split('/').collect();
    parts.iter().enumerate().any(|(i, part)| {
        *part == "crds"
            && i + 1 < parts.len()
            && (i == 1 || (i >= 3 && parts.get(i - 2) == Some(&"charts")))
    })
}

/// The CRDs of the charts and the objects of the manifest releases of one component, on the oldest
/// Kubernetes version.
#[derive(Default)]
#[expect(
    clippy::disallowed_types,
    reason = "a CRD is an object whose schema has any shape"
)]
pub(super) struct Seen {
    charts: BTreeMap<String, Vec<Value>>,
    releases: BTreeMap<String, Vec<Value>>,
}

#[expect(
    clippy::disallowed_types,
    reason = "a CRD is an object whose schema has any shape"
)]
impl Seen {
    /// Notes the render `objects` of `release` named `name`, whose parsed documents are `docs`.
    pub(super) fn note(
        &mut self,
        release: &Release,
        name: &str,
        objects: &[u8],
        docs: &[Value],
    ) -> Result<(), String> {
        match release {
            Release::Helm(_) => {
                self.charts.insert(name.to_owned(), crds_of(objects)?);
            }
            Release::Manifest(_) => {
                self.releases.insert(name.to_owned(), docs.to_vec());
            }
            Release::Inline(_) | Release::Unknown => {}
        }
        Ok(())
    }

    /// Adds a problem for each chart whose `<chart>-crds` release differs from its `crds/`.
    pub(super) fn problems(&self, found: &mut Problems) {
        for (chart, crds) in &self.charts {
            let release = format!("{chart}-crds");
            if let Some(listed) = self.releases.get(&release)
                && let Some(message) = difference(crds, listed)
            {
                found.push(
                    FieldPath::root(),
                    RenderProblem::CrdRelease { release, message },
                );
            }
        }
    }
}

/// What differs between the CRDs of the chart and the objects of its CRD release, or `None`.
#[expect(
    clippy::disallowed_types,
    reason = "a CRD is an object whose schema has any shape"
)]
pub(super) fn difference(chart: &[Value], release: &[Value]) -> Option<String> {
    let by_name = |docs: &'_ [Value]| -> BTreeMap<String, Value> {
        docs.iter()
            .map(|d| {
                let name = d
                    .as_object()
                    .and_then(|o| o.get("metadata"))
                    .and_then(Value::as_object)
                    .and_then(|m| m.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                (name.to_owned(), d.clone())
            })
            .collect()
    };
    let (chart, release) = (by_name(chart), by_name(release));
    let missing: Vec<&str> = chart
        .keys()
        .filter(|n| !release.contains_key(*n))
        .map(String::as_str)
        .collect();
    let extra: Vec<&str> = release
        .keys()
        .filter(|n| !chart.contains_key(*n))
        .map(String::as_str)
        .collect();
    let changed: Vec<&str> = chart
        .iter()
        .filter(|(n, doc)| release.get(*n).is_some_and(|other| other != *doc))
        .map(|(n, _)| n.as_str())
        .collect();
    let mut parts = Vec::new();
    for (what, names) in [
        ("missing from the release", missing),
        ("not in the chart", extra),
        ("different from the chart", changed),
    ] {
        if !names.is_empty() {
            parts.push(format!("{what}: {}", names.join(", ")));
        }
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn crd(source: &str, name: &str) -> String {
        format!(
            "---\n# Source: {source}\napiVersion: apiextensions.k8s.io/v1\n\
             kind: CustomResourceDefinition\nmetadata:\n  name: {name}\n"
        )
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a CRD is an object whose schema has any shape"
    )]
    fn names(docs: &[Value]) -> Vec<&str> {
        docs.iter()
            .map(|d| d["metadata"]["name"].as_str().unwrap())
            .collect()
    }

    /// Given the output of `helm template --include-crds`, when its CRDs are taken, then those
    /// from a `crds/` directory of the chart or of a subchart are kept in order, and a template
    /// of a subchart that is named `crds` is not.
    #[test]
    fn only_the_documents_from_a_crds_directory_are_taken() {
        let out = format!(
            "{}{}{}---\n# Source: web/templates/cm.yaml\napiVersion: v1\nkind: ConfigMap\n\
             metadata:\n  name: c\n---\n# Source: web/charts/crds/templates/job.yaml\n\
             apiVersion: batch/v1\nkind: Job\nmetadata:\n  name: j\n",
            crd("web/crds/a.yaml", "a"),
            crd("web/charts/sub/crds/b.yaml", "b"),
            crd("web/charts/sub/charts/crds/crds/c.yaml", "c"),
        );
        // Helm copies a file of `crds/` as it is: this one starts with `---` and holds two CRDs.
        let out = format!(
            "{out}---\n# Source: web/crds/d.yaml\n---\n{}---\n{}",
            crd("x", "d").trim_start_matches("---\n# Source: x\n"),
            crd("x", "e").trim_start_matches("---\n# Source: x\n"),
        );
        assert_eq!(
            names(&crds_of(out.as_bytes()).unwrap()),
            ["a", "b", "c", "d", "e"]
        );
        assert_eq!(crds_of(b"").unwrap().len(), 0);
    }

    /// Given the CRDs of a chart and the objects of its CRD release, when they are compared, then
    /// an equal set is no difference, and a missing, an extra and a changed CRD each fail.
    #[test]
    fn a_crd_release_that_differs_from_the_chart_is_found() {
        let doc = |name: &str, field: &str| json!({"kind": "CustomResourceDefinition", "metadata": {"name": name}, "spec": {"f": field}});
        let chart = vec![doc("a", "1"), doc("b", "1")];
        assert_eq!(difference(&chart, &[doc("b", "1"), doc("a", "1")]), None);
        let found = difference(&chart, &[doc("a", "2"), doc("c", "1")]).unwrap();
        assert_eq!(
            found,
            "missing from the release: b; not in the chart: c; different from the chart: a"
        );
    }
}
