//! What someone changed with `helm upgrade` since the Job's last upgrade of a release, which the
//! Job keeps in the release's Overrides layer.
#![expect(clippy::disallowed_types, reason = "Helm values of any chart's shape")]

use serde::Deserialize;
use serde_json::{Map, Value};

/// The values of a chart release, of the chart's own shape.
pub(crate) type Values = Map<String, Value>;

/// The description of each revision the Job's `helm upgrade` writes. Helm keeps it per revision;
/// release labels cannot mark the Job's revisions, because an upgrade merges them.
pub(crate) const DESCRIPTION: &str = "zeabur-catalog-job";

/// One revision of `helm history --output json`.
#[derive(Deserialize)]
pub(crate) struct Entry {
    revision: u32,
    status: String,
    #[serde(default)]
    description: String,
}

/// The deployed revision and the Job's last revision before it, when someone else deployed it.
/// `None` when the Job deployed it, or when no revision is the Job's. A failed upgrade gets
/// another description from Helm, and the revision before it stays deployed.
pub(crate) fn changed_since_job(history: &[Entry]) -> Option<(u32, u32)> {
    let deployed = (history.iter())
        .filter(|r| r.status == "deployed")
        .max_by_key(|r| r.revision)?;
    if deployed.description == DESCRIPTION {
        return None;
    }
    let job = (history.iter())
        .filter(|r| {
            r.revision < deployed.revision
                && r.status == "superseded"
                && r.description == DESCRIPTION
        })
        .max_by_key(|r| r.revision)?;
    Some((deployed.revision, job.revision))
}

/// The paths of `now` that `job` does not have or has with another value, with their values in
/// `now`. A list is one value, as Helm replaces a list. A null, which removes a key, is left out.
pub(crate) fn changed(job: &Values, now: &Values) -> Values {
    now.iter()
        .filter_map(|(key, value)| {
            let kept = match (job.get(key), value) {
                (_, Value::Null) => return None,
                (None, Value::Object(value)) => {
                    let inner = changed(&Values::new(), value);
                    if inner.is_empty() {
                        return None;
                    }
                    Value::Object(inner)
                }
                (Some(Value::Object(was)), Value::Object(value)) => {
                    let inner = changed(was, value);
                    if inner.is_empty() {
                        return None;
                    }
                    Value::Object(inner)
                }
                (Some(was), value) if was == value => return None,
                (_, value) => value.clone(),
            };
            Some((key.clone(), kept))
        })
        .collect()
}

/// Puts each path of `from` into `into`, as `helm upgrade -f` merges a later file.
pub(crate) fn merge(into: &mut Values, from: Values) {
    for (key, value) in from {
        match (into.get_mut(&key), value) {
            (Some(Value::Object(inner)), Value::Object(from)) => merge(inner, from),
            (Some(slot), value) => *slot = value,
            (None, value) => {
                into.insert(key, value);
            }
        }
    }
}

/// The dotted path of each value of `values`.
pub(crate) fn paths(values: &Values) -> Vec<String> {
    values
        .iter()
        .flat_map(|(key, value)| match value {
            Value::Object(inner) if !inner.is_empty() => paths(inner)
                .into_iter()
                .map(|path| format!("{key}.{path}"))
                .collect(),
            Value::Object(_)
            | Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_) => vec![key.clone()],
        })
        .collect()
}

/// The values `helm get values --output json` prints, which is `null` for none.
pub(crate) fn from_json(text: &[u8]) -> Result<Values, String> {
    serde_json::from_slice::<Option<Values>>(text)
        .map(Option::unwrap_or_default)
        .map_err(|e| e.to_string())
}

/// The values of a values file, which may be empty.
pub(crate) fn from_yaml(text: &[u8]) -> Result<Values, String> {
    if text.iter().all(u8::is_ascii_whitespace) {
        return Ok(Values::new());
    }
    serde_saphyr::from_slice::<Option<Values>>(text)
        .map(Option::unwrap_or_default)
        .map_err(|e| e.to_string())
}

/// `values` as a values file.
pub(crate) fn to_yaml(values: &Values) -> Result<String, String> {
    serde_saphyr::to_string(values).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(value: Value) -> Values {
        let Value::Object(map) = value else {
            panic!("{value}");
        };
        map
    }

    /// Given the values of the Job's last upgrade and of a later `helm upgrade --reuse-values
    /// --set`, the paths the person added or changed are kept, and the rest is not.
    #[test]
    fn a_helm_upgrade_keeps_the_paths_it_added_or_changed() {
        let job = map(json!({
            "replicas": 1,
            "image": {"tag": "1.0", "pullPolicy": "IfNotPresent"},
            "args": ["--a"],
            "removed": true,
        }));
        let now = map(json!({
            "replicas": 1,
            "image": {"tag": "1.1", "pullPolicy": "IfNotPresent"},
            "args": ["--a", "--b"],
            "resources": {"limits": {"memory": "1Gi"}},
            "nulled": null,
            "feature": {"enabled": null, "name": "a"},
            "empty": {"enabled": null},
        }));
        let kept = changed(&job, &now);
        assert_eq!(
            Value::Object(kept.clone()),
            json!({
                "image": {"tag": "1.1"},
                "args": ["--a", "--b"],
                "resources": {"limits": {"memory": "1Gi"}},
                "feature": {"name": "a"},
            })
        );
        assert_eq!(
            paths(&kept),
            [
                "args",
                "feature.name",
                "image.tag",
                "resources.limits.memory"
            ]
        );
        let mut overrides = map(json!({"image": {"repository": "mirror"}, "args": ["--c"]}));
        merge(&mut overrides, kept);
        assert_eq!(
            Value::Object(overrides),
            json!({
                "image": {"repository": "mirror", "tag": "1.1"},
                "args": ["--a", "--b"],
                "resources": {"limits": {"memory": "1Gi"}},
                "feature": {"name": "a"},
            })
        );
    }

    /// Given a history whose last upgrade by the Job failed, the Job's last deployed revision is
    /// the base, and a history without the Job's revisions keeps nothing.
    #[test]
    fn only_a_revision_someone_else_deployed_after_the_jobs_is_kept() {
        let revision = |revision, status: &str, description: &str| Entry {
            revision,
            status: status.to_owned(),
            description: description.to_owned(),
        };
        let history = [
            revision(1, "superseded", DESCRIPTION),
            revision(2, "superseded", "Upgrade complete"),
            revision(3, "deployed", "Upgrade complete"),
            revision(4, "failed", "Upgrade \"web\" failed: timed out"),
        ];
        assert_eq!(changed_since_job(&history), Some((3, 1)));
        let ours = [
            revision(1, "superseded", "Upgrade complete"),
            revision(2, "deployed", DESCRIPTION),
        ];
        assert_eq!(changed_since_job(&ours), None);
        let before_jobs = [revision(1, "deployed", "Install complete")];
        assert_eq!(changed_since_job(&before_jobs), None);
    }
}
