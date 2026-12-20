//! The ApplySet of an inline or manifest release: the record of the objects the engine applied
//! for it, so an upgrade deletes the ones the release no longer holds [kep-3659].
//!
//! The labels and annotations are kubectl's [kubectl-applyset]. Each release has one parent, a
//! Secret in its namespace. Each object of the release carries [`PART_OF`] with the parent's
//! [`ID`]; that label is the record. The parent lists the group-kinds and the other namespaces of
//! its members, so a plan knows where to list them. Namespaces and CRDs are not members: deleting
//! one deletes everything in it or of its kind, so the engine never prunes them.
//!
//! [kep-3659]: https://github.com/kubernetes/enhancements/tree/master/keps/sig-cli/3659-kubectl-apply-prune
//! [kubectl-applyset]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/kubectl/pkg/cmd/apply/applyset.go

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use k8s_openapi::Resource;
use k8s_openapi::api::core::v1::{Namespace, Secret};
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube_core::DynamicObject;
use sha2::{Digest as _, Sha256};

/// The prefix of every ApplySet label and annotation.
pub const PREFIX: &str = "applyset.kubernetes.io/";
/// The label that makes an object a parent, with its ID as the value.
pub const ID: &str = "applyset.kubernetes.io/id";
/// The label of a member, with its parent's ID as the value.
pub const PART_OF: &str = "applyset.kubernetes.io/part-of";
/// The annotation naming the tool that manages the set, as `<tool>/<version>`.
pub const TOOLING: &str = "applyset.kubernetes.io/tooling";
/// The annotation listing the group-kinds of the members, as `Kind.group`, sorted.
pub const GROUP_KINDS: &str = "applyset.kubernetes.io/contains-group-kinds";
/// The annotation listing the namespaces of members other than the parent's, sorted.
pub const ADDITIONAL_NAMESPACES: &str = "applyset.kubernetes.io/additional-namespaces";
/// The engine's [`TOOLING`].
pub const ZEABUR_TOOLING: &str = "zeabur/v1";

/// A group and a kind, as an ApplySet lists them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GroupKind {
    /// The API group; empty for the core group.
    pub group: String,
    /// The kind.
    pub kind: String,
}

impl GroupKind {
    /// The group-kind of `object`; `None` without `apiVersion` and `kind`.
    #[must_use]
    pub fn of(object: &DynamicObject) -> Option<Self> {
        let types = object.types.as_ref()?;
        let group = types.api_version.split_once('/').map_or("", |(g, _)| g);
        Some(Self {
            group: group.to_owned(),
            kind: types.kind.clone(),
        })
    }

    /// Whether objects of this group-kind can be members. A namespace or a CRD cannot.
    #[must_use]
    pub fn can_be_member(&self) -> bool {
        let is = |group: &str, kind: &str| self.group == group && self.kind == kind;
        !is(Namespace::GROUP, Namespace::KIND)
            && !is(
                CustomResourceDefinition::GROUP,
                CustomResourceDefinition::KIND,
            )
    }
}

impl fmt::Display for GroupKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.group.is_empty() {
            f.write_str(&self.kind)
        } else {
            write!(f, "{}.{}", self.kind, self.group)
        }
    }
}

/// The ID of the parent Secret `name` in `namespace`:
/// `applyset-<base64url(sha256(<name>.<namespace>.Secret.))>-v1`.
#[must_use]
pub fn id(name: &str, namespace: &str) -> String {
    let hash = Sha256::digest(format!(
        "{name}.{namespace}.{}.{}",
        Secret::KIND,
        Secret::GROUP
    ));
    format!("applyset-{}-v1", URL_SAFE_NO_PAD.encode(hash))
}

/// The name of the parent of `release` of `component`.
#[must_use]
pub fn parent_name(component: &str, release: &str) -> String {
    format!("applyset-{component}-{release}")
}

/// The parent Secret `name` in `namespace`, listing `group_kinds` and the member `namespaces`
/// other than its own.
#[must_use]
pub fn parent(
    name: &str,
    namespace: &str,
    group_kinds: &BTreeSet<GroupKind>,
    namespaces: &BTreeSet<String>,
) -> Secret {
    let mut annotations = BTreeMap::from([
        (TOOLING.to_owned(), ZEABUR_TOOLING.to_owned()),
        (GROUP_KINDS.to_owned(), join(group_kinds)),
    ]);
    let others: BTreeSet<&String> = namespaces.iter().filter(|n| *n != namespace).collect();
    if !others.is_empty() {
        annotations.insert(ADDITIONAL_NAMESPACES.to_owned(), join(others));
    }
    Secret {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some(namespace.to_owned()),
            labels: Some(BTreeMap::from([(ID.to_owned(), id(name, namespace))])),
            annotations: Some(annotations),
            ..ObjectMeta::default()
        },
        ..Secret::default()
    }
}

/// The group-kinds a parent lists in [`GROUP_KINDS`].
#[must_use]
pub fn group_kinds(metadata: &ObjectMeta) -> BTreeSet<GroupKind> {
    split(metadata, GROUP_KINDS)
        .map(|gk| {
            let (kind, group) = gk.split_once('.').unwrap_or((gk, ""));
            GroupKind {
                group: group.to_owned(),
                kind: kind.to_owned(),
            }
        })
        .collect()
}

/// The namespaces a parent lists in [`ADDITIONAL_NAMESPACES`].
#[must_use]
pub fn additional_namespaces(metadata: &ObjectMeta) -> BTreeSet<String> {
    split(metadata, ADDITIONAL_NAMESPACES)
        .map(str::to_owned)
        .collect()
}

/// Sets the lists of `parent` to the union of its own and `group_kinds` and `namespaces`.
pub fn widen(
    parent: &mut ObjectMeta,
    group_kinds: &BTreeSet<GroupKind>,
    namespaces: &BTreeSet<String>,
) {
    let all_kinds: BTreeSet<GroupKind> = self::group_kinds(parent)
        .into_iter()
        .chain(group_kinds.iter().cloned())
        .collect();
    let own = parent.namespace.clone().unwrap_or_default();
    let all_namespaces: BTreeSet<String> = additional_namespaces(parent)
        .into_iter()
        .chain(namespaces.iter().cloned())
        .filter(|n| *n != own)
        .collect();
    let annotations = parent.annotations.get_or_insert_default();
    annotations.insert(GROUP_KINDS.to_owned(), join(&all_kinds));
    if !all_namespaces.is_empty() {
        annotations.insert(ADDITIONAL_NAMESPACES.to_owned(), join(&all_namespaces));
    }
}

/// Whether `found` has the same ApplySet labels and annotations as `desired`, none more.
#[must_use]
pub fn holds(desired: &ObjectMeta, found: &ObjectMeta) -> bool {
    fn ours(map: Option<&BTreeMap<String, String>>) -> BTreeMap<&String, &String> {
        map.into_iter()
            .flatten()
            .filter(|(k, _)| k.starts_with(PREFIX))
            .collect()
    }
    ours(desired.labels.as_ref()) == ours(found.labels.as_ref())
        && ours(desired.annotations.as_ref()) == ours(found.annotations.as_ref())
}

/// The ID of the set `metadata` is the parent of.
#[must_use]
pub fn parent_id(metadata: &ObjectMeta) -> Option<&String> {
    metadata.labels.as_ref()?.get(ID)
}

fn split<'a>(metadata: &'a ObjectMeta, key: &str) -> impl Iterator<Item = &'a str> {
    let value = metadata.annotations.as_ref().and_then(|a| a.get(key));
    value
        .into_iter()
        .flat_map(|v| v.split(','))
        .filter(|s| !s.is_empty())
}

fn join<T: fmt::Display>(items: impl IntoIterator<Item = T>) -> String {
    items
        .into_iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gk(group: &str, kind: &str) -> GroupKind {
        GroupKind {
            group: group.to_owned(),
            kind: kind.to_owned(),
        }
    }

    /// Given the parent Secret `my-set` in `test`, then its ID is the one kubectl's
    /// `TestApplySetParentManagement` expects.
    #[test]
    fn the_id_is_the_one_kubectl_computes() {
        assert_eq!(
            id("my-set", "test"),
            "applyset-0eFHV8ySqp7XoShsGvyWFQD3s96yqwHmzc4e0HR1dsY-v1"
        );
    }

    /// Given members in the parent's namespace and in another, then the parent lists their
    /// group-kinds as `Kind.group` and only the other namespace.
    #[test]
    fn a_parent_lists_its_kinds_and_other_namespaces() {
        let kinds = BTreeSet::from([gk("cert-manager.io", "Issuer"), gk("", "ConfigMap")]);
        let namespaces = BTreeSet::from(["zot".to_owned(), "kube-system".to_owned()]);
        let parent = parent("applyset-a-b", "zot", &kinds, &namespaces);
        let annotations = parent.metadata.annotations.unwrap_or_default();
        assert_eq!(
            annotations.get(GROUP_KINDS).map(String::as_str),
            Some("ConfigMap,Issuer.cert-manager.io")
        );
        assert_eq!(
            annotations.get(ADDITIONAL_NAMESPACES).map(String::as_str),
            Some("kube-system")
        );
    }

    /// Given a parent's annotations, then they read back as the group-kinds written.
    #[test]
    fn group_kinds_read_back() {
        let kinds = BTreeSet::from([gk("networking.k8s.io", "NetworkPolicy"), gk("", "Service")]);
        let parent = parent("p", "n", &kinds, &BTreeSet::new());
        assert_eq!(group_kinds(&parent.metadata), kinds);
    }

    /// Given a parent that lists a kind the release no longer has, when it is widened by the
    /// release's kinds, then it lists both.
    #[test]
    fn widening_keeps_the_kinds_already_listed() {
        let mut found = parent(
            "p",
            "n",
            &BTreeSet::from([gk("", "ConfigMap")]),
            &BTreeSet::new(),
        )
        .metadata;
        widen(
            &mut found,
            &BTreeSet::from([gk("", "Service")]),
            &BTreeSet::from(["other".to_owned()]),
        );
        assert_eq!(
            group_kinds(&found),
            BTreeSet::from([gk("", "ConfigMap"), gk("", "Service")])
        );
        assert_eq!(
            additional_namespaces(&found),
            BTreeSet::from(["other".to_owned()])
        );
    }

    /// Given a found object with an ApplySet annotation the desired one does not have, then it
    /// does not hold it, so the write that removes the annotation happens.
    #[test]
    fn an_extra_applyset_annotation_does_not_hold() {
        let desired = parent("p", "n", &BTreeSet::new(), &BTreeSet::new()).metadata;
        let mut found = desired.clone();
        found
            .annotations
            .get_or_insert_default()
            .insert(ADDITIONAL_NAMESPACES.to_owned(), "x".to_owned());
        assert!(!holds(&desired, &found));
        found
            .annotations
            .get_or_insert_default()
            .remove(ADDITIONAL_NAMESPACES);
        found
            .annotations
            .get_or_insert_default()
            .insert("other".to_owned(), "x".to_owned());
        assert!(holds(&desired, &found));
    }

    /// Namespaces and CRDs are never members.
    #[test]
    fn namespaces_and_crds_are_not_members() {
        assert!(!gk("", "Namespace").can_be_member());
        assert!(!gk("apiextensions.k8s.io", "CustomResourceDefinition").can_be_member());
        assert!(gk("", "ConfigMap").can_be_member());
    }
}
