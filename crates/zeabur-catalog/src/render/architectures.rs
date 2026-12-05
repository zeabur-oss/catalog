//! The rules of `architectures`: each image that a component or template runs has a manifest for
//! each listed architecture, and when the list leaves out an architecture that the catalog tests,
//! each workload selects listed ones.
#![expect(
    clippy::disallowed_types,
    reason = "a rendered object may be of any kind"
)]

use std::collections::BTreeSet;

use k8s_openapi::api::core::v1::{NodeSelectorRequirement, PodSpec};
use serde_json::Value;
use zeabur_catalog_engine::pod_security;
use zeabur_catalog_format::common::Architecture;
use zeabur_catalog_format::problem::{ArchitectureProblem, ObjectName};

/// The node label that holds the architecture of a node.
const LABEL: &str = "kubernetes.io/arch";

/// What `architectures` finds in `docs`, the objects of a component or template, with the
/// architectures of each image from `lookup`. Nothing when `architectures` is empty.
pub(crate) fn problems(
    architectures: &[Architecture],
    docs: &[Value],
    lookup: impl Fn(&str) -> Result<BTreeSet<String>, String>,
) -> Vec<ArchitectureProblem> {
    if architectures.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut images = BTreeSet::new();
    let subset = Architecture::TESTED
        .iter()
        .any(|tested| !architectures.contains(tested));
    for doc in docs {
        let Ok(Some(template)) = pod_security::pod_template(doc) else {
            continue;
        };
        let spec = template.spec.unwrap_or_default();
        images.extend(
            spec.init_containers
                .iter()
                .flatten()
                .chain(&spec.containers)
                .filter_map(|c| c.image.clone()),
        );
        if subset && !selects(&spec, architectures) {
            found.push(ArchitectureProblem::NotSelected {
                object: object_name(doc),
            });
        }
    }
    for image in images {
        match lookup(&image) {
            Ok(has) => {
                for &architecture in architectures {
                    if !has.contains(architecture.as_str()) {
                        found.push(ArchitectureProblem::NoImage {
                            image: image.clone(),
                            architecture,
                        });
                    }
                }
            }
            Err(message) => found.push(ArchitectureProblem::Registry { image, message }),
        }
    }
    found
}

fn object_name(doc: &Value) -> ObjectName {
    #[derive(Default, serde::Deserialize)]
    struct Head {
        #[serde(default)]
        kind: String,
        #[serde(default)]
        metadata: k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta,
    }
    let head = <Head as serde::Deserialize>::deserialize(doc).unwrap_or_default();
    ObjectName {
        kind: head.kind,
        name: head.metadata.name.unwrap_or_default(),
    }
}

/// Whether the pods of `spec` run only on nodes of `architectures`: by `nodeSelector`, or by
/// a required node affinity whose every term limits the architecture to them.
fn selects(spec: &PodSpec, architectures: &[Architecture]) -> bool {
    let listed = |value: &str| architectures.iter().any(|a| a.as_str() == value);
    if spec
        .node_selector
        .as_ref()
        .and_then(|s| s.get(LABEL))
        .is_some_and(|value| listed(value))
    {
        return true;
    }
    let terms = spec
        .affinity
        .as_ref()
        .and_then(|a| a.node_affinity.as_ref())
        .and_then(|a| {
            a.required_during_scheduling_ignored_during_execution
                .as_ref()
        })
        .map_or(&[][..], |r| r.node_selector_terms.as_slice());
    !terms.is_empty()
        && terms.iter().all(|term| {
            term.match_expressions
                .iter()
                .flatten()
                .any(|e| limits(e, architectures))
        })
}

/// Whether `expression` lets a node in only when its architecture is one of `architectures`, as
/// far as the architectures that the catalog tests go.
fn limits(expression: &NodeSelectorRequirement, architectures: &[Architecture]) -> bool {
    if expression.key != LABEL {
        return false;
    }
    let values = expression.values.as_deref().unwrap_or_default();
    let listed = |value: &String| architectures.iter().any(|a| a.as_str() == value);
    match expression.operator.as_str() {
        "In" => !values.is_empty() && values.iter().all(listed),
        "NotIn" => Architecture::TESTED
            .iter()
            .filter(|tested| !architectures.contains(tested))
            .all(|left_out| values.iter().any(|v| v == left_out.as_str())),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn deployment(name: &str, spec: &Value) -> Value {
        let mut pod = json!({"containers": [{"name": "app", "image": format!("{name}:1")}]});
        if let (Value::Object(pod), Value::Object(extra)) = (&mut pod, spec) {
            pod.extend(extra.clone());
        }
        json!({"apiVersion": "apps/v1", "kind": "Deployment", "metadata": {"name": name},
               "spec": {"template": {"spec": pod}}})
    }

    fn amd64() -> BTreeSet<String> {
        BTreeSet::from(["amd64".to_owned()])
    }

    fn not_selected(found: &[ArchitectureProblem]) -> Vec<String> {
        found
            .iter()
            .filter_map(|p| {
                let ArchitectureProblem::NotSelected { object } = p else {
                    return None;
                };
                Some(object.name.clone())
            })
            .collect()
    }

    fn affinity(operator: &str, values: &[&str]) -> Value {
        json!({"affinity": {"nodeAffinity": {"requiredDuringSchedulingIgnoredDuringExecution":
            {"nodeSelectorTerms": [{"matchExpressions":
                [{"key": "kubernetes.io/arch", "operator": operator, "values": values}]}]}}}})
    }

    #[test]
    fn a_subset_needs_each_workload_to_select_it() {
        let docs = [
            deployment("free", &json!({})),
            deployment(
                "selector",
                &json!({"nodeSelector": {"kubernetes.io/arch": "amd64"}}),
            ),
            deployment(
                "wrong",
                &json!({"nodeSelector": {"kubernetes.io/arch": "arm64"}}),
            ),
            deployment("in", &affinity("In", &["amd64"])),
            deployment("not-in", &affinity("NotIn", &["arm64"])),
            deployment("in-both", &affinity("In", &["amd64", "arm64"])),
            json!({"apiVersion": "v1", "kind": "Service", "metadata": {"name": "svc"}}),
        ];
        let found = problems(&[Architecture::Amd64], &docs, |_| Ok(amd64()));
        assert_eq!(not_selected(&found), ["free", "wrong", "in-both"]);
        assert!(
            found
                .iter()
                .all(|p| matches!(p, ArchitectureProblem::NotSelected { .. }))
        );
    }

    #[test]
    fn every_tested_architecture_needs_no_selection() {
        let docs = [deployment("free", &json!({}))];
        let both = |_: &str| Ok(BTreeSet::from(["amd64".to_owned(), "arm64".to_owned()]));
        let found = problems(&Architecture::TESTED, &docs, both);
        assert_eq!(found, []);
    }

    #[test]
    fn each_image_has_each_listed_architecture() {
        let docs = [
            deployment("app", &json!({})),
            deployment("broken", &json!({})),
        ];
        let lookup = |image: &str| {
            if image.starts_with("broken") {
                Err("HTTP 404".to_owned())
            } else {
                Ok(amd64())
            }
        };
        let found = problems(&Architecture::TESTED, &docs, lookup);
        assert_eq!(
            found,
            [
                ArchitectureProblem::NoImage {
                    image: "app:1".to_owned(),
                    architecture: Architecture::Arm64
                },
                ArchitectureProblem::Registry {
                    image: "broken:1".to_owned(),
                    message: "HTTP 404".to_owned()
                },
            ]
        );
    }

    #[test]
    fn no_list_asks_no_registry() {
        let docs = [deployment("app", &json!({}))];
        let found = problems(&[], &docs, |_| panic!("asked the registry"));
        assert_eq!(found, []);
    }
}
