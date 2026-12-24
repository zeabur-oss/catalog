//! The rules of `architectures`: each image that a component or template runs has a manifest for
//! each listed architecture, and when the list leaves out an architecture that the catalog tests,
//! each workload selects listed ones.
#![expect(
    clippy::disallowed_types,
    reason = "a rendered object may be of any kind"
)]

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{
    Affinity, Container, NodeAffinity, NodeSelectorRequirement, PodSpec, PodTemplateSpec,
};
use serde::Deserialize;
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
        images.extend(catalog_images(doc));
        let specs = match pod_security::pod_template(doc) {
            Ok(Some(template)) => vec![template.spec.unwrap_or_default()],
            Ok(None) => operator_pods(doc),
            Err(_) => continue,
        };
        for spec in &specs {
            images.extend(
                spec.init_containers
                    .iter()
                    .flatten()
                    .chain(&spec.containers)
                    .filter_map(|c| c.image.clone())
                    .filter(|image| !image.is_empty()),
            );
        }
        if subset && specs.iter().any(|spec| !selects(spec, architectures)) {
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

/// The fields of a database of an operator that a template may use (`lint/operators.rs`) that
/// name its images and where it schedules its pods.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Operator {
    api_version: String,
    kind: String,
    spec: OperatorSpec,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct OperatorSpec {
    /// CloudNativePG.
    image_name: Option<String>,
    /// Dragonfly, MariaDB, Percona, SeaweedFS and the VictoriaMetrics operator.
    image: Option<OperatorImage>,
    init_image: Option<String>,
    backup: Images,
    node_selector: Option<BTreeMap<String, String>>,
    affinity: OperatorAffinity,
    /// MOCO.
    pod_template: Option<PodTemplateSpec>,
    /// Percona: each replica set schedules its own pods.
    replsets: Vec<Replset>,
}

/// An image as one reference, or as the VictoriaMetrics operator splits it.
#[derive(Deserialize)]
#[serde(untagged)]
enum OperatorImage {
    Reference(String),
    Parts { repository: String, tag: String },
}

impl OperatorImage {
    fn reference(self) -> String {
        match self {
            Self::Reference(image) => image,
            Self::Parts { repository, tag } => format!("{repository}:{tag}"),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Images {
    image: Option<String>,
}

/// `affinity` of CloudNativePG (with its own `nodeSelector`), Dragonfly, MariaDB, SeaweedFS and
/// the VictoriaMetrics operator.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct OperatorAffinity {
    node_selector: Option<BTreeMap<String, String>>,
    node_affinity: Option<NodeAffinity>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Replset {
    node_selector: Option<BTreeMap<String, String>>,
    affinity: ReplsetAffinity,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ReplsetAffinity {
    advanced: Option<Affinity>,
}

/// The pods that `doc` makes its operator run, when it is a database of an operator that a
/// template may use: a pod spec with the images of each pod and where the resource schedules
/// it. Empty for any other object. A CloudNativePG `Cluster` that takes its image from an image
/// catalog has no image here: `catalog_images` checks the catalog's images where it is defined.
fn operator_pods(doc: &Value) -> Vec<PodSpec> {
    // An object of another shape breaks the operator's own schema, which the dry run checks.
    let Operator {
        api_version,
        kind,
        spec,
    } = Operator::deserialize(doc).unwrap_or_default();
    let image = spec.image.map(OperatorImage::reference);
    let pod = |images: &[&Option<String>], node_selector, node_affinity| PodSpec {
        containers: images
            .iter()
            .filter_map(|image| image.as_ref())
            .map(|image| Container {
                name: "pod".to_owned(),
                image: Some(image.clone()),
                ..Container::default()
            })
            .collect(),
        node_selector,
        affinity: Some(Affinity {
            node_affinity,
            ..Affinity::default()
        }),
        ..PodSpec::default()
    };
    match (api_version.as_str(), kind.as_str()) {
        ("postgresql.cnpg.io/v1", "Cluster") => vec![pod(
            &[&spec.image_name],
            spec.affinity.node_selector,
            spec.affinity.node_affinity,
        )],
        ("dragonflydb.io/v1alpha1", "Dragonfly")
        | ("k8s.mariadb.com/v1alpha1", "MariaDB")
        | ("seaweed.seaweedfs.com/v1", "Seaweed")
        | ("operator.victoriametrics.com/v1beta1", "VMSingle")
        | ("operator.victoriametrics.com/v1", "VLSingle" | "VTSingle") => {
            vec![pod(
                &[&image],
                spec.node_selector,
                spec.affinity.node_affinity,
            )]
        }
        ("moco.cybozu.com/v1beta2", "MySQLCluster") => {
            vec![spec.pod_template.and_then(|t| t.spec).unwrap_or_default()]
        }
        ("psmdb.percona.com/v1", "PerconaServerMongoDB") => {
            let images = [&image, &spec.init_image, &spec.backup.image];
            if spec.replsets.is_empty() {
                return vec![pod(&images, None, None)];
            }
            spec.replsets
                .into_iter()
                .map(|replset| {
                    let affinity = replset.affinity.advanced.and_then(|a| a.node_affinity);
                    pod(&images, replset.node_selector, affinity)
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// The images that `doc` lists, when it is a CloudNativePG `ImageCatalog` or
/// `ClusterImageCatalog`: a `Cluster` with `imageCatalogRef` runs one of them. A catalog schedules
/// no pod, so only its images are checked. Empty for any other object.
fn catalog_images(doc: &Value) -> Vec<String> {
    #[derive(Default, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Catalog {
        #[serde(default)]
        api_version: String,
        #[serde(default)]
        kind: String,
        #[serde(default)]
        spec: CatalogSpec,
    }
    #[derive(Default, Deserialize)]
    struct CatalogSpec {
        #[serde(default)]
        images: Vec<CatalogImage>,
    }
    #[derive(Deserialize)]
    struct CatalogImage {
        #[serde(default)]
        image: String,
    }
    let catalog = Catalog::deserialize(doc).unwrap_or_default();
    if catalog.api_version != "postgresql.cnpg.io/v1"
        || !matches!(
            catalog.kind.as_str(),
            "ImageCatalog" | "ClusterImageCatalog"
        )
    {
        return Vec::new();
    }
    catalog
        .spec
        .images
        .into_iter()
        .map(|entry| entry.image)
        .filter(|image| !image.is_empty())
        .collect()
}

fn object_name(doc: &Value) -> ObjectName {
    #[derive(Default, Deserialize)]
    struct Head {
        #[serde(default)]
        kind: String,
        #[serde(default)]
        metadata: k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta,
    }
    let head = Head::deserialize(doc).unwrap_or_default();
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

    /// An operator's database counts as a workload: its image is looked up, and with a subset it
    /// selects the subset in the operator's own fields.
    #[test]
    fn an_operator_database_is_checked_like_a_workload() {
        let cnpg = |affinity: Value| {
            json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                   "metadata": {"name": "db"},
                   "spec": {"imageName": "postgres:18", "affinity": affinity}})
        };
        let selected = cnpg(json!({"nodeSelector": {"kubernetes.io/arch": "amd64"}}));
        let dragonfly = json!({"apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
            "metadata": {"name": "cache"}, "spec": {"image": "dragonfly:1",
            "affinity": affinity("In", &["amd64"])["affinity"]}});
        let mongo = json!({"apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
            "metadata": {"name": "mongo"}, "spec": {"image": "mongod:8", "replsets": [
                {"name": "rs0", "nodeSelector": {"kubernetes.io/arch": "amd64"}},
                {"name": "rs1"}]}});
        let seaweed = json!({"apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Seaweed",
            "metadata": {"name": "files"}, "spec": {"image": "seaweedfs:4"}});
        let metrics = json!({"apiVersion": "operator.victoriametrics.com/v1beta1",
            "kind": "VMSingle", "metadata": {"name": "metrics"},
            "spec": {"image": {"repository": "victoria-metrics", "tag": "v1"},
                     "nodeSelector": {"kubernetes.io/arch": "amd64"}}});
        let docs = [
            cnpg(json!({})),
            selected,
            dragonfly,
            mongo,
            seaweed,
            metrics,
        ];
        let asked = std::cell::RefCell::new(BTreeSet::new());
        let lookup = |image: &str| {
            asked.borrow_mut().insert(image.to_owned());
            Ok(amd64())
        };
        let found = problems(&[Architecture::Amd64], &docs, lookup);
        assert_eq!(not_selected(&found), ["db", "mongo", "files"]);
        assert_eq!(
            asked.into_inner(),
            BTreeSet::from(
                [
                    "dragonfly:1",
                    "mongod:8",
                    "postgres:18",
                    "seaweedfs:4",
                    "victoria-metrics:v1"
                ]
                .map(str::to_owned)
            )
        );
    }

    #[test]
    fn an_image_catalog_is_checked_for_its_images_only() {
        let docs = [
            json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "ClusterImageCatalog",
                   "metadata": {"name": "standard"},
                   "spec": {"images": [{"major": 17, "image": "postgresql:17"},
                                       {"major": 18, "image": "postgresql:18"}]}}),
            json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                   "metadata": {"name": "db"},
                   "spec": {"imageCatalogRef": {"apiGroup": "postgresql.cnpg.io",
                            "kind": "ClusterImageCatalog", "name": "standard", "major": 18},
                            "affinity": {"nodeSelector": {"kubernetes.io/arch": "amd64"}}}}),
        ];
        let lookup = |image: &str| {
            if image == "postgresql:17" {
                Ok(BTreeSet::from(["arm64".to_owned()]))
            } else {
                Ok(amd64())
            }
        };
        let found = problems(&[Architecture::Amd64], &docs, lookup);
        assert_eq!(
            found,
            [ArchitectureProblem::NoImage {
                image: "postgresql:17".to_owned(),
                architecture: Architecture::Amd64
            }]
        );
    }

    #[test]
    fn no_list_asks_no_registry() {
        let docs = [deployment("app", &json!({}))];
        let found = problems(&[], &docs, |_| panic!("asked the registry"));
        assert_eq!(found, []);
    }
}
