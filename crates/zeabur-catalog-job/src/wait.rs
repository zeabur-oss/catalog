//! The wait until every object of a release is Current by kstatus.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use k8s_openapi::jiff::Timestamp;
use kube_core::DynamicObject;
use serde::Deserialize;
use zeabur_catalog_engine::job::ObjectRef;
use zeabur_catalog_engine::progress::explain;
use zeabur_catalog_engine::readiness::Status;

use crate::tool::capture;

/// How often the objects are read again.
const INTERVAL: Duration = Duration::from_secs(2);

/// What one read of the objects says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Read {
    /// Every object is Current.
    Current,
    /// Objects that are not Current yet, and why.
    Waiting(Vec<(ObjectRef, String)>),
    /// An object that will not become Current without a change, and why.
    Failed(String),
}

/// Reads the objects of `file` until each of `expected` is Current, calling `waiting` whenever
/// the reason an object waits changes.
///
/// # Errors
///
/// An object fails, a read fails, or `deadline` passes first.
pub(crate) fn until_current(
    file: &Path,
    expected: &[ObjectRef],
    namespace: &str,
    deadline: Instant,
    mut waiting: impl FnMut(&ObjectRef, &str),
) -> Result<(), String> {
    let mut told: BTreeMap<ObjectRef, String> = BTreeMap::new();
    loop {
        let listed = capture(
            Command::new("kubectl")
                .args(["get", "--ignore-not-found", "--output=json", "--namespace"])
                .arg(namespace)
                .arg("--filename")
                .arg(file),
        )?;
        let pending = match read(expected, namespace, &found(&listed)?, Timestamp::now()) {
            Read::Current => return Ok(()),
            Read::Failed(why) => return Err(why),
            Read::Waiting(pending) => pending,
        };
        for (object, why) in &pending {
            if told.get(object) != Some(why) {
                waiting(object, why);
                told.insert(object.clone(), why.clone());
            }
        }
        if Instant::now() >= deadline {
            let names: Vec<String> = pending
                .iter()
                .map(|(o, why)| format!("{o}: {why}"))
                .collect();
            return Err(format!("not Current in time: {}", names.join("; ")));
        }
        sleep(INTERVAL);
    }
}

/// The objects of `kubectl get --output=json`: one object, a `List`, or nothing.
pub(crate) fn found(listed: &[u8]) -> Result<Vec<DynamicObject>, String> {
    #[derive(Deserialize)]
    struct List {
        #[serde(default)]
        items: Vec<DynamicObject>,
    }
    if listed.iter().all(u8::is_ascii_whitespace) {
        return Ok(Vec::new());
    }
    let object: DynamicObject = serde_json::from_slice(listed).map_err(|e| e.to_string())?;
    if object.types.as_ref().is_some_and(|t| t.kind == "List") {
        let list: List = serde_json::from_slice(listed).map_err(|e| e.to_string())?;
        return Ok(list.items);
    }
    Ok(vec![object])
}

/// Whether each of `expected` is Current among `found`: an object without a namespace is in
/// `namespace` when its kind is namespaced.
pub(crate) fn read(
    expected: &[ObjectRef],
    namespace: &str,
    found: &[DynamicObject],
    now: Timestamp,
) -> Read {
    let mut pending = Vec::new();
    for object in expected {
        let group = object.api_version.rsplit_once('/').map_or("", |(g, _)| g);
        let matching = found.iter().find(|o| {
            o.types.as_ref().is_some_and(|t| t.kind == object.kind)
                && o.metadata.name.as_deref() == Some(&object.name)
                && match (&object.namespace, &o.metadata.namespace) {
                    (Some(want), Some(got)) => want == got,
                    (None, Some(got)) => got == namespace,
                    (_, None) => true,
                }
        });
        let Some(matching) = matching else {
            pending.push((object.clone(), "not found".to_owned()));
            continue;
        };
        match explain(group, &object.kind, matching, now) {
            Some((Status::Current, _)) => {}
            Some((Status::InProgress, why)) => pending.push((object.clone(), why)),
            Some((Status::Failed, why)) => return Read::Failed(format!("{object}: {why}")),
            None => pending.push((object.clone(), "its status does not read".to_owned())),
        }
    }
    if pending.is_empty() {
        Read::Current
    } else {
        Read::Waiting(pending)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_types,
        reason = "objects as JSON, as kubectl writes them"
    )]

    use serde_json::{Value, json};

    use super::*;

    fn deployment(ready: i32) -> Value {
        json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "web", "namespace": "app", "generation": 1},
            "spec": {"replicas": 1},
            "status": {"observedGeneration": 1, "replicas": 1, "updatedReplicas": 1,
                       "readyReplicas": ready, "availableReplicas": ready,
                       "conditions": [{"type": "Available",
                                       "status": if ready == 1 { "True" } else { "False" }}]}
        })
    }

    fn web() -> ObjectRef {
        ObjectRef {
            api_version: "apps/v1".to_owned(),
            kind: "Deployment".to_owned(),
            namespace: None,
            name: "web".to_owned(),
        }
    }

    fn objects(value: &Value) -> Vec<DynamicObject> {
        found(value.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn a_deployment_with_its_replicas_ready_in_the_release_namespace_is_current() {
        let listed = objects(&json!({"apiVersion": "v1", "kind": "List",
                                     "items": [deployment(1)]}));
        assert_eq!(
            read(&[web()], "app", &listed, Timestamp::UNIX_EPOCH),
            Read::Current
        );
    }

    #[test]
    fn an_object_not_ready_or_not_found_waits_with_its_reason() {
        let listed = objects(&deployment(0));
        let Read::Waiting(pending) = read(&[web()], "app", &listed, Timestamp::UNIX_EPOCH) else {
            panic!("not waiting");
        };
        assert_eq!(pending[0].0, web());
        assert_ne!(pending[0].1, "");
        assert_eq!(
            read(&[web()], "app", &found(b"").unwrap(), Timestamp::UNIX_EPOCH),
            Read::Waiting(vec![(web(), "not found".to_owned())])
        );
    }

    #[test]
    fn an_object_of_another_namespace_is_not_the_one_expected() {
        let listed = objects(&deployment(1));
        assert_eq!(
            read(&[web()], "other", &listed, Timestamp::UNIX_EPOCH),
            Read::Waiting(vec![(web(), "not found".to_owned())])
        );
    }
}
