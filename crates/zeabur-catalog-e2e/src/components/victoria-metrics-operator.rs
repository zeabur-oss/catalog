//! The pre-delete hook must stay in the operator namespace.

use kube::api::{ApiResource, DynamicObject, GroupVersionKind, PostParams};

use super::ComponentTest;
use crate::checks::Context;
use crate::{Result, S3};

pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        reinstall: Some(|ctx| Box::pin(after_reinstall(ctx))),
        ..ComponentTest::default()
    }
}

const RULE: &str = "apiVersion: operator.victoriametrics.com/v1beta1
kind: VMRule
metadata: {name: catalog-e2e}
spec:
  groups:
    - name: delivery
      rules: [{record: catalog_delivery, expr: vector(7)}]
";

fn rule() -> ApiResource {
    ApiResource::from_gvk(&GroupVersionKind::gvk(
        "operator.victoriametrics.com",
        "v1beta1",
        "VMRule",
    ))
}

async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.chart(
        "victoria-metrics-operator",
        "deployment/victoria-metrics-operator",
    )
    .await?;
    // The trial checks the UID of this rule after reinstall.
    ctx.apply_custom(RULE).await?;
    // The hook must delete this copy. Do not include it in the UID check.
    let local: DynamicObject = serde_saphyr::from_str(RULE)?;
    ctx.cluster
        .api(&rule(), Some("observability"))
        .create(&PostParams::default(), &local)
        .await?;
    Ok(())
}

async fn after_reinstall(ctx: &Context<'_>) -> Result {
    if ctx
        .cluster
        .api(&rule(), Some("observability"))
        .get_opt("catalog-e2e")
        .await?
        .is_some()
    {
        return Err("cleanup left the local VMRule".into());
    }
    for resource in ["clusterrole", "clusterrolebinding"] {
        ctx.until(
            None,
            &format!("{resource}/victoria-metrics-operator-cleanup-hook"),
            60,
            |_| true,
        )
        .await?;
    }
    Ok(())
}
