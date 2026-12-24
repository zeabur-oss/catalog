//! Writing the next step of a [`Plan`] to the cluster.
//!
//! [`apply_next`] writes the first pending step when the steps before it are ready:
//! a release often needs the one before it, so the caller writes one step, plans again, and
//! writes the next. It writes nothing while the plan is [`Plan::held`], has a
//! [`Plan::missing`] value, or its first step that is not ready is waiting or failed.
//!
//! Each object of the step is dry-run first, and written only when every object of its group
//! passed its dry run (`dryRun=All`) [k8s-dry-run]. Namespaces are their own group and go
//! first, because the dry run of an object in a namespace that does not exist fails. A delete
//! sends the `uid` the plan read as its precondition, so it fails with `409 Conflict` when the
//! object was deleted and made again after the plan [k8s-delete-options]. A delete that finds
//! the object gone counts as done.
//!
//! The engine makes no rights decision: a refused write comes back as [`ApplyError::Stopped`],
//! with the writes kube-apiserver confirmed before it. An apply is not one transaction, and the
//! engine takes nothing back and repeats nothing.
//!
//! [k8s-dry-run]: https://kubernetes.io/docs/reference/using-api/api-concepts/#dry-run
//! [k8s-delete-options]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/delete-options/

use k8s_openapi::Resource as _;
use k8s_openapi::api::core::v1::Namespace;
use kube_core::ApiResource;
use kube_core::params::DeleteParams;

use crate::cluster::{Cluster, ClusterError, Written};
use crate::install::Refusal;
use crate::objects::HelmChart;
use crate::plan::{Op, Place, Plan, Write};
use crate::progress::Progress;

/// What [`apply_next`] wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// The index in [`Plan::steps`] of the step it wrote; `None` when it wrote nothing.
    pub step: Option<usize>,
    /// Each object it wrote, in order. A delete that found the object gone is not here.
    pub written: Vec<ObjectWritten>,
}

/// One object [`apply_next`] wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectWritten {
    /// Where it went.
    pub place: Place,
    /// kube-apiserver's answer: the object's `uid`, `resourceVersion` and `generation`.
    pub written: Written,
}

/// Why [`apply_next`] stopped.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ApplyError {
    /// A required Secret key has no value, or a release's values fail its `settings`.
    #[error(transparent)]
    Missing(Refusal),
    /// A write or its dry run failed.
    #[error(transparent)]
    Stopped(Box<Stopped>),
}

/// The write a step stopped at, and what the step wrote before it.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("cannot {} {} {}{}: {error}", verb(op), .place.resource.kind, .place.name, dry(*.dry_run))]
pub struct Stopped {
    /// The index in [`Plan::steps`] of the step.
    pub step: usize,
    /// Each object kube-apiserver confirmed, in order.
    pub written: Vec<ObjectWritten>,
    /// Where the object of the failed write goes.
    pub place: Place,
    /// What was sent.
    pub op: Op,
    /// It was the dry run.
    pub dry_run: bool,
    /// Why it failed.
    pub error: ClusterError,
}

impl Stopped {
    /// Whether the write may have been made: it was sent, and its answer was lost.
    #[must_use]
    pub const fn uncertain(&self) -> bool {
        !self.dry_run
            && matches!(
                self.error,
                ClusterError::Transport(_) | ClusterError::Decode(_)
            )
    }
}

const fn verb(op: &Op) -> &'static str {
    match op {
        Op::Apply { .. } | Op::ApplySettings => "apply",
        Op::Delete(_) => "delete",
    }
}

const fn dry(dry_run: bool) -> &'static str {
    if dry_run { " (dry run)" } else { "" }
}

/// Writes the next step of `plan` whose earlier steps are ready, and reports each write's
/// `uid`, `resourceVersion` and `generation`.
///
/// It sends each write by its [`Op`]: [`Op::Apply`] as [`Cluster::apply`],
/// [`Op::ApplySettings`] as [`Cluster::apply_settings`], and
/// [`Op::Delete`] as [`Cluster::delete`] with its preconditions. A write whose kind the cluster
/// does not serve, or a delete of an object that is gone, sends nothing.
///
/// A waiting step sends nothing. The caller plans again after a write or a cluster change.
///
/// # Errors
///
/// [`ApplyError::Missing`] when the plan has a missing value, and [`ApplyError::Stopped`] when a
/// write or its dry run fails. A failed dry run stops the step before the write of its group.
pub async fn apply_next(cluster: &impl Cluster, plan: &Plan) -> Result<Applied, ApplyError> {
    if let Some(missing) = &plan.missing {
        return Err(ApplyError::Missing(missing.clone()));
    }
    let next = (plan.steps.iter().enumerate()).find(|(_, s)| s.progress != Progress::Ready);
    let Some((index, step)) = next else {
        return Ok(Applied::default());
    };
    if step.progress != Progress::Pending || plan.held {
        return Ok(Applied::default());
    }
    let (namespaces, rest): (Vec<&Write>, Vec<&Write>) = step.writes.iter().partition(|w| {
        w.place
            .as_ref()
            .is_some_and(|p| p.resource.kind == Namespace::KIND)
    });
    let mut written = Vec::new();
    for (dry_run, group) in [
        (true, &namespaces),
        (false, &namespaces),
        (true, &rest),
        (false, &rest),
    ] {
        for write in group {
            let Some(place) = &write.place else {
                continue;
            };
            let sent = match &write.op {
                Op::Apply { force } => {
                    cluster
                        .apply(&place.resource, &write.object, *force, dry_run)
                        .await
                }
                Op::ApplySettings => {
                    cluster
                        .apply_settings(&place.resource, &write.object, dry_run)
                        .await
                }
                Op::Delete(Some(preconditions)) => {
                    let params = DeleteParams {
                        dry_run,
                        preconditions: Some(preconditions.clone()),
                        ..cascade(&place.resource)
                    };
                    cluster
                        .delete(
                            &place.resource,
                            place.namespace.as_deref(),
                            &place.name,
                            &params,
                        )
                        .await
                }
                Op::Delete(None) => continue,
            };
            let answer = match sent {
                Ok(answer) => answer,
                // The object went away after the plan read it, which is what the delete wants.
                Err(e) if matches!(write.op, Op::Delete(_)) && e.is_not_found() => continue,
                Err(error) => {
                    return Err(ApplyError::Stopped(Box::new(Stopped {
                        step: index,
                        written,
                        place: place.clone(),
                        op: write.op.clone(),
                        dry_run,
                        error,
                    })));
                }
            };
            if !dry_run {
                written.push(ObjectWritten {
                    place: place.clone(),
                    written: answer,
                });
            }
        }
    }
    Ok(Applied {
        step: (!written.is_empty()).then_some(index),
        written,
    })
}

/// How the deletion of an object of `resource` treats its dependents.
///
/// In the foreground, the object stays until the dependents that block its deletion are gone
/// [k8s-foreground]. An operator makes a workload from a custom resource, so a removal that sees
/// the custom resource gone also knows that the workload is gone.
///
/// A `HelmChart` goes in the background. Its finalizer already keeps it until helm-controller
/// uninstalled the release, with a Job that the `HelmChart` owns [helm-controller]. In a
/// foreground deletion, the `HelmChart` can go while the release stays.
///
/// [k8s-foreground]: https://kubernetes.io/docs/concepts/architecture/garbage-collection/#foreground-deletion
/// [helm-controller]: https://github.com/k3s-io/helm-controller/blob/master/pkg/controllers/chart/chart.go
fn cascade(resource: &ApiResource) -> DeleteParams {
    if resource.group == HelmChart::GROUP && resource.kind == HelmChart::KIND {
        DeleteParams::background()
    } else {
        DeleteParams::foreground()
    }
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::core::v1::ConfigMap;
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
    use kube_core::params::{Preconditions, PropagationPolicy};
    use kube_core::{DynamicObject, Status};

    use super::*;
    use crate::cluster::fake::{self, FakeCluster, ready};
    use crate::objects::{FIELD_MANAGER, HelmChartConfig, SETTINGS_FIELD_MANAGER};
    use crate::plan::{Action, StepPlan};
    use crate::progress::Awaited;

    fn resource<K: kube_core::Resource<DynamicType = ()>>() -> ApiResource {
        ApiResource::erase::<K>(&())
    }

    fn write<K: kube_core::Resource<DynamicType = ()>>(
        namespace: Option<&str>,
        name: &str,
        op: Op,
    ) -> Write {
        let resource = resource::<K>();
        let mut object = DynamicObject::new(name, &resource);
        object.metadata.namespace = namespace.map(str::to_owned);
        Write {
            object,
            place: Some(Place {
                resource,
                namespace: namespace.map(str::to_owned),
                name: name.to_owned(),
            }),
            namespace: namespace.map(str::to_owned),
            op,
            warnings: Vec::new(),
        }
    }

    fn step(progress: Progress, writes: Vec<Write>) -> StepPlan {
        StepPlan {
            component: "demo".to_owned(),
            release: "demo".to_owned(),
            progress,
            writes,
        }
    }

    fn plan(steps: Vec<StepPlan>) -> Plan {
        Plan {
            action: Action::Install,
            components: vec!["demo".to_owned()],
            steps,
            checks: Vec::new(),
            warnings: Vec::new(),
            settings: Vec::new(),
            secrets: Vec::new(),
            leftovers: Vec::new(),
            done: false,
            held: false,
            missing: None,
            ours: false,
        }
    }

    fn cluster() -> FakeCluster {
        FakeCluster::new("v1.36.5+k3s1", Vec::new())
    }

    fn names(written: &[ObjectWritten]) -> Vec<&str> {
        written.iter().map(|w| w.place.name.as_str()).collect()
    }

    /// Each write the cluster got, as `(kind, name, dry_run)`.
    fn sent(cluster: &FakeCluster) -> Vec<(String, String, bool)> {
        (cluster.writes().into_iter())
            .map(|w| (w.kind, w.name, w.dry_run))
            .collect()
    }

    fn entry(kind: &str, name: &str, dry_run: bool) -> (String, String, bool) {
        (kind.to_owned(), name.to_owned(), dry_run)
    }

    /// Given a step that lists its namespace after the object in it, when it is applied, then
    /// the namespace is dry-run and written first, and each write reports its `uid`,
    /// `resourceVersion` and `generation`.
    #[test]
    fn namespaces_are_written_first() {
        let cluster = cluster();
        let plan = plan(vec![step(
            Progress::Pending,
            vec![
                write::<ConfigMap>(Some("demo"), "settings", Op::Apply { force: false }),
                write::<Namespace>(None, "demo", Op::Apply { force: false }),
            ],
        )]);
        let applied = ready(apply_next(&cluster, &plan)).unwrap();
        assert_eq!(
            sent(&cluster),
            [
                entry("Namespace", "demo", true),
                entry("Namespace", "demo", false),
                entry("ConfigMap", "settings", true),
                entry("ConfigMap", "settings", false),
            ]
        );
        assert_eq!(applied.step, Some(0));
        let reported: Vec<_> = (applied.written.iter())
            .map(|w| (w.place.name.as_str(), w.written.clone()))
            .collect();
        let stored = |resource: &ApiResource, namespace, name| {
            let metadata = cluster.object(resource, namespace, name).unwrap().metadata;
            Written {
                uid: metadata.uid,
                resource_version: metadata.resource_version,
                generation: metadata.generation,
                warnings: Vec::new(),
            }
        };
        assert_eq!(
            reported,
            [
                ("demo", stored(&resource::<Namespace>(), None, "demo")),
                (
                    "settings",
                    stored(&resource::<ConfigMap>(), Some("demo"), "settings")
                ),
            ]
        );
        assert!(reported.iter().all(|(_, w)| w.uid.is_some()
            && w.resource_version.is_some()
            && w.generation.is_some()));
    }

    /// Given an object that admission refuses, when its step is applied, then its dry run fails,
    /// the step stops, and no write of the object or of the objects after it is sent.
    #[test]
    fn a_failed_dry_run_stops_the_step() {
        let cluster = cluster();
        let refusal = Status::failure("denied by policy", "Invalid").with_code(422);
        cluster.fail_apply(
            &resource::<ConfigMap>(),
            Some("demo"),
            "settings",
            refusal.clone(),
        );
        let plan = plan(vec![step(
            Progress::Pending,
            vec![
                write::<Namespace>(None, "demo", Op::Apply { force: false }),
                write::<ConfigMap>(Some("demo"), "settings", Op::Apply { force: false }),
                write::<ConfigMap>(Some("demo"), "after", Op::Apply { force: false }),
            ],
        )]);
        let applied = ready(apply_next(&cluster, &plan));
        let Err(ApplyError::Stopped(stopped)) = applied else {
            panic!("the step went on: {applied:?}");
        };
        assert_eq!(
            (stopped.step, stopped.place.name.as_str(), stopped.dry_run),
            (0, "settings", true)
        );
        assert!(!stopped.uncertain());
        assert_eq!(stopped.error, refusal.into());
        assert_eq!(names(&stopped.written), ["demo"]);
        assert_eq!(
            sent(&cluster),
            [
                entry("Namespace", "demo", true),
                entry("Namespace", "demo", false),
                entry("ConfigMap", "settings", true),
            ]
        );
        let maps = resource::<ConfigMap>();
        assert_eq!(cluster.object(&maps, Some("demo"), "settings"), None);
        assert_eq!(cluster.object(&maps, Some("demo"), "after"), None);
    }

    /// Given a write whose answer is lost, when its step is applied, then the step stops, reports
    /// the writes that were confirmed and that this one may have been made, and does not send it
    /// again. A dry run whose answer is lost made nothing.
    #[test]
    fn a_lost_answer_leaves_the_write_uncertain() {
        let cluster = cluster();
        cluster.lose_apply(&resource::<ConfigMap>(), Some("demo"), "settings");
        let plan = plan(vec![step(
            Progress::Pending,
            vec![
                write::<Namespace>(None, "demo", Op::Apply { force: false }),
                write::<ConfigMap>(Some("demo"), "settings", Op::Apply { force: false }),
                write::<ConfigMap>(Some("demo"), "after", Op::Apply { force: false }),
            ],
        )]);
        let Err(ApplyError::Stopped(mut stopped)) = ready(apply_next(&cluster, &plan)) else {
            panic!("the step went on");
        };
        assert_eq!(names(&stopped.written), ["demo"]);
        assert_eq!(stopped.place.name, "settings");
        assert!(stopped.uncertain());
        assert_eq!(
            sent(&cluster).last(),
            Some(&entry("ConfigMap", "settings", false))
        );
        stopped.dry_run = true;
        assert!(!stopped.uncertain());
    }

    /// Given an object changed after the plan read it, when its delete is applied, then the
    /// delete fails with `409 Conflict` and the object stays.
    #[test]
    fn a_delete_whose_precondition_fails_keeps_the_object() {
        let cluster = cluster();
        let maps = resource::<ConfigMap>();
        let read = cluster.put(
            &maps,
            write::<ConfigMap>(Some("demo"), "settings", Op::Apply { force: false }).object,
        );
        cluster.put(&maps, read.clone());
        let preconditions = Preconditions {
            uid: read.metadata.uid,
            resource_version: read.metadata.resource_version,
        };
        let plan = plan(vec![step(
            Progress::Pending,
            vec![write::<ConfigMap>(
                Some("demo"),
                "settings",
                Op::Delete(Some(preconditions)),
            )],
        )]);
        let applied = ready(apply_next(&cluster, &plan));
        assert!(matches!(
            applied,
            Err(ApplyError::Stopped(ref s)) if s.dry_run && s.error.is_conflict()
        ));
        assert!(cluster.object(&maps, Some("demo"), "settings").is_some());
        assert_eq!(sent(&cluster), [entry("ConfigMap", "settings", true)]);
    }

    /// Given an object deleted after the plan read it, when its delete is applied, then the
    /// delete counts as done and the step goes on.
    #[test]
    fn a_delete_of_an_object_already_gone_counts_as_done() {
        let cluster = cluster();
        let maps = resource::<ConfigMap>();
        let kept = cluster.put(
            &maps,
            write::<ConfigMap>(Some("demo"), "kept", Op::Apply { force: false }).object,
        );
        let gone = Preconditions {
            uid: Some("uid-gone".to_owned()),
            resource_version: Some("7".to_owned()),
        };
        let current = Preconditions {
            uid: kept.metadata.uid,
            resource_version: kept.metadata.resource_version,
        };
        let plan = plan(vec![step(
            Progress::Pending,
            vec![
                write::<ConfigMap>(Some("demo"), "gone", Op::Delete(Some(gone))),
                write::<ConfigMap>(Some("demo"), "deleting", Op::Delete(None)),
                write::<ConfigMap>(Some("demo"), "kept", Op::Delete(Some(current))),
            ],
        )]);
        let applied = ready(apply_next(&cluster, &plan)).unwrap();
        assert_eq!(names(&applied.written), ["kept"]);
        assert_eq!(cluster.object(&maps, Some("demo"), "kept"), None);
        assert_eq!(
            sent(&cluster),
            [
                entry("ConfigMap", "gone", true),
                entry("ConfigMap", "kept", true),
                entry("ConfigMap", "gone", false),
                entry("ConfigMap", "kept", false),
            ]
        );
    }

    /// Given a `HelmChart`, when it is deleted, then the deletion is in the background: in the
    /// foreground, the `HelmChart` can go while its release stays.
    #[test]
    fn a_helm_chart_is_deleted_in_the_background() {
        let policy = cascade(&resource::<HelmChart>()).propagation_policy;
        assert!(matches!(policy, Some(PropagationPolicy::Background)));
    }

    /// Given a step with a release's `HelmChart` objects and its person's layer, when it is
    /// applied, then only the layer is sent forced, as `zeabur-settings`; the rest as `zeabur`,
    /// never forced.
    #[test]
    fn the_settings_write_is_forced_as_zeabur_settings() {
        let cluster = cluster();
        let plan = plan(vec![step(
            Progress::Pending,
            vec![
                write::<Namespace>(None, "demo", Op::Apply { force: false }),
                write::<ConfigMap>(Some("demo"), "settings", Op::Apply { force: false }),
                write::<HelmChartConfig>(Some("demo"), "demo", Op::ApplySettings),
            ],
        )]);
        ready(apply_next(&cluster, &plan)).unwrap();
        let managers: Vec<_> = (cluster.writes().into_iter())
            .filter(|w| !w.dry_run)
            .map(|w| (w.kind, w.field_manager, w.force))
            .collect();
        assert_eq!(
            managers,
            [
                ("Namespace".to_owned(), Some(FIELD_MANAGER), false),
                ("ConfigMap".to_owned(), Some(FIELD_MANAGER), false),
                (
                    "HelmChartConfig".to_owned(),
                    Some(SETTINGS_FIELD_MANAGER),
                    true
                ),
            ]
        );
        assert!(
            (cluster.writes().iter())
                .all(|w| w.op == fake::Op::Apply && (w.force == (w.kind == "HelmChartConfig")))
        );
    }

    /// Given a step whose `ConfigMap` the caller takes over, when it is applied, then that
    /// write and its dry run are sent forced as `zeabur`, and the namespace is not.
    #[test]
    fn a_taken_over_write_is_sent_forced() {
        let cluster = cluster();
        let plan = plan(vec![step(
            Progress::Pending,
            vec![
                write::<Namespace>(None, "demo", Op::Apply { force: false }),
                write::<ConfigMap>(Some("demo"), "settings", Op::Apply { force: true }),
            ],
        )]);
        ready(apply_next(&cluster, &plan)).unwrap();
        let sent: Vec<_> = (cluster.writes().into_iter())
            .map(|w| (w.kind, w.dry_run, w.field_manager, w.force))
            .collect();
        assert_eq!(
            sent,
            [
                ("Namespace".to_owned(), true, Some(FIELD_MANAGER), false),
                ("Namespace".to_owned(), false, Some(FIELD_MANAGER), false),
                ("ConfigMap".to_owned(), true, Some(FIELD_MANAGER), true),
                ("ConfigMap".to_owned(), false, Some(FIELD_MANAGER), true),
            ]
        );
    }

    /// Given a plan whose first step is ready, the next step is written. Given a held plan, a
    /// waiting or failed step, a missing value or only ready steps, nothing is written.
    #[test]
    fn only_the_next_step_is_written() {
        let steps = || {
            vec![
                step(
                    Progress::Ready,
                    vec![write::<Namespace>(
                        None,
                        "first",
                        Op::Apply { force: false },
                    )],
                ),
                step(
                    Progress::Pending,
                    vec![write::<Namespace>(
                        None,
                        "second",
                        Op::Apply { force: false },
                    )],
                ),
                step(
                    Progress::Pending,
                    vec![write::<Namespace>(
                        None,
                        "third",
                        Op::Apply { force: false },
                    )],
                ),
            ]
        };
        let cluster = cluster();
        let applied = ready(apply_next(&cluster, &plan(steps()))).unwrap();
        assert_eq!(applied.step, Some(1));
        assert_eq!(
            sent(&cluster),
            [
                entry("Namespace", "second", true),
                entry("Namespace", "second", false)
            ]
        );

        let mut held = plan(steps());
        held.held = true;
        let mut failed = plan(steps());
        failed.steps[1].progress = Progress::Failed("the Job failed".to_owned());
        let mut waiting = plan(steps());
        waiting.steps[1].progress =
            Progress::Waiting(Awaited::of(Namespace::KIND, &ObjectMeta::default(), None));
        let mut done = plan(steps());
        done.steps.truncate(1);
        for plan in [held, failed, waiting, done] {
            let cluster = self::cluster();
            assert_eq!(ready(apply_next(&cluster, &plan)), Ok(Applied::default()));
            assert_eq!(sent(&cluster), []);
        }

        let mut missing = plan(steps());
        missing.missing = Some(Refusal::Unknown("demo".to_owned()));
        let cluster = self::cluster();
        assert!(matches!(
            ready(apply_next(&cluster, &missing)),
            Err(ApplyError::Missing(_))
        ));
        assert_eq!(sent(&cluster), []);
    }
}
