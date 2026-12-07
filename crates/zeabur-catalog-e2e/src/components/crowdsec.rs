//! Test data for crowdsec.

use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::Pod;
use kube::api::ListParams;
use kube::{Api, ResourceExt as _};
use zeabur_catalog_engine::steps::dynamic;

use super::ComponentTest;
use crate::checks::{Context, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        security: "privileged",
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    let agents = Api::<Pod>::namespaced(ctx.cluster.client().clone(), "crowdsec");
    let agent = agents
        .list(&ListParams::default().labels("k8s-app=crowdsec,type=agent"))
        .await?
        .items
        .into_iter()
        .find(|pod| !containers(pod).is_empty())
        .ok_or("CrowdSec has no running agent Pod")?;
    let old = containers(&agent);
    let node = agent
        .spec
        .as_ref()
        .and_then(|spec| spec.node_name.clone())
        .ok_or("agent Pod has no node")?;
    let mut restart: Job = serde_saphyr::from_str(RESTART)?;
    let spec = restart
        .spec
        .as_mut()
        .and_then(|job| job.template.spec.as_mut())
        .ok_or("restart Job has no Pod spec")?;
    spec.node_name = Some(node);
    ctx.apply_object(dynamic(&restart)?).await?;
    ctx.ready(None, "job/agent-restart", 480).await?;
    ctx.until(
        Some("crowdsec"),
        &format!("pod/{}", agent.name_any()),
        480,
        |o| {
            typed::<Pod>(o, |pod| {
                let new = containers(&pod);
                !new.is_empty()
                    && new.iter().all(|id| !old.contains(id))
                    && pod
                        .status
                        .and_then(|status| status.conditions)
                        .is_some_and(|conditions| {
                            conditions
                                .iter()
                                .any(|c| c.type_ == "Ready" && c.status == "True")
                        })
            })
        },
    )
    .await
}

/// Runtime container IDs of the agent Pod.
fn containers(pod: &Pod) -> Vec<String> {
    pod.status
        .as_ref()
        .and_then(|status| status.container_statuses.as_ref())
        .into_iter()
        .flatten()
        .filter_map(|container| container.container_id.clone())
        .collect()
}

/// `Job` applied for agent-restarts.
const RESTART: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: agent-restart, namespace: catalog-smoke}
spec:
  backoffLimit: 0
  activeDeadlineSeconds: 420
  template:
    spec:
      restartPolicy: Never
      hostPID: true
      containers:
        - name: restart
          image: crowdsecurity/crowdsec:v1.8.2@sha256:65b74942f7e7ed5c60fde4ac15fc4ba715904c398c8b16dd451f4907d90347d4
          securityContext: {privileged: true, runAsUser: 0}
          command:
            - sh
            - -c
            - |
              # The agent's crowdsec process; the LAPI's has no DISABLE_LOCAL_API.
              agent() {
                for p in /proc/[0-9]*; do
                  [ "$(cat $p/comm 2>/dev/null)" = crowdsec ] || continue
                  if tr '\0' '\n' < $p/environ 2>/dev/null | grep -qx DISABLE_LOCAL_API=true; then
                    echo ${p#/proc/}
                    return
                  fi
                done
              }
              old=$(agent)
              [ -n "$old" ] || exit 1
              net=$(readlink /proc/$old/ns/net)
              for p in /proc/[0-9]*; do
                if [ "$(cat $p/comm 2>/dev/null)" = pause ] && [ "$(readlink $p/ns/net)" = "$net" ]; then
                  echo "killing the sandbox of pid $old"
                  kill -KILL "${p#/proc/}"
                  exit $?
                fi
              done
              exit 1
"#;
