//! Test data for keda.

use std::time::Duration;

use k8s_openapi::api::authorization::v1::{
    ResourceAttributes, SubjectAccessReview, SubjectAccessReviewSpec,
};
use k8s_openapi::api::rbac::v1::RoleBinding;
use kube::Api;
use kube::api::PostParams;
use tokio::time::{Instant, sleep};

use super::ComponentTest;
use crate::checks::{Context, deadline};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Someone with `edit` in one project changes its `ScaledObjects`, and no others.
async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.apply::<RoleBinding>(EDITOR).await?;
    // The controller manager adds KEDA's rules to `edit` some time after the install.
    let end = deadline(60);
    while !may_patch(ctx, Some("catalog-smoke"), "scaledobjects").await? {
        if Instant::now() >= end {
            return Err("an editor of a project cannot change its ScaledObjects".into());
        }
        sleep(Duration::from_secs(2)).await;
    }
    for (namespace, resource) in [
        (Some("default"), "scaledobjects"),
        (None, "clustertriggerauthentications"),
    ] {
        if may_patch(ctx, namespace, resource).await? {
            return Err(
                format!("an editor of one project can change {resource} in {namespace:?}").into(),
            );
        }
    }
    Ok(())
}

/// Whether the user of [`EDITOR`] may patch `resource` of KEDA in `namespace`.
async fn may_patch(ctx: &Context<'_>, namespace: Option<&str>, resource: &str) -> Result<bool> {
    let review = SubjectAccessReview {
        spec: SubjectAccessReviewSpec {
            user: Some("catalog-editor".to_owned()),
            resource_attributes: Some(ResourceAttributes {
                group: Some("keda.sh".to_owned()),
                resource: Some(resource.to_owned()),
                verb: Some("patch".to_owned()),
                namespace: namespace.map(str::to_owned),
                ..ResourceAttributes::default()
            }),
            ..SubjectAccessReviewSpec::default()
        },
        ..SubjectAccessReview::default()
    };
    let answer = Api::<SubjectAccessReview>::all(ctx.cluster.client().clone())
        .create(&PostParams::default(), &review)
        .await?;
    Ok(answer.status.is_some_and(|status| status.allowed))
}

/// An editor of the project `catalog-smoke`.
const EDITOR: &str = "apiVersion: rbac.authorization.k8s.io/v1
kind: RoleBinding
metadata: {name: editor, namespace: catalog-smoke}
roleRef: {apiGroup: rbac.authorization.k8s.io, kind: ClusterRole, name: edit}
subjects: [{apiGroup: rbac.authorization.k8s.io, kind: User, name: catalog-editor}]
";
