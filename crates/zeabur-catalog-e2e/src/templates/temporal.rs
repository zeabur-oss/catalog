//! Test data for temporal.

use kube::ResourceExt as _;
use kube::api::ListParams;

use super::TemplateTest;
use crate::checks::{Context, Http, condition};
use crate::{Result, S3};

/// Starts a workflow through the HTTP API of the server, whose image has no Temporal CLI.
const START: &str = r#"wget -q -O- --header 'Content-Type: application/json' \
--post-data '{"workflowType":{"name":"e2e"},"taskQueue":{"name":"e2e"}}' \
"http://$(hostname -i):7243/api/v1/namespaces/default/workflows/e2e""#;

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Exercises the installed template.
async fn check(ctx: &Context<'_>) -> Result {
    // Postgresql-ready.
    ctx.until(None, "clusters.postgresql.cnpg.io/temporal-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Default-namespace-exists.
    Http {
        service: "temporal-ui",
        port: 8080,
        path: "/api/v1/namespaces/default",
        post: None,
        status: 200,
        contains: "\"NAMESPACE_STATE_REGISTERED\"",
    }
    .check(ctx, 900)
    .await?;
    // Workflow-started.
    let pod = ctx
        .pods()
        .list(&ListParams::default().labels("app.kubernetes.io/name=temporal"))
        .await?
        .items
        .into_iter()
        .next()
        .ok_or("temporal has no Pod")?;
    ctx.exec(&pod.name_any(), "temporal", ["sh", "-c", START], 60)
        .await?;
    // Workflow-listed.
    Http {
        service: "temporal-ui",
        port: 8080,
        path: "/api/v1/namespaces/default/workflows",
        post: None,
        status: 200,
        contains: "\"workflowId\": \"e2e\"",
    }
    .check(ctx, 60)
    .await?;
    Ok(())
}
