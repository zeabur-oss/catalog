//! Test data for librechat.

use k8s_openapi::api::core::v1::Secret;
use kube::api::DynamicObject;

use super::TemplateTest;
use crate::checks::{Context, Http, condition, field, object};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        setup: Some(setup),
        timeout: 1200,
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Makes the objects to apply before the template.
fn setup() -> Result<Vec<DynamicObject>> {
    Ok(vec![object::<Secret>(SETUP)?])
}

/// Exercises the installed template.
async fn check(ctx: &Context<'_>) -> Result {
    // Librechat-ready.
    Http {
        service: "librechat",
        port: 3080,
        path: "/health",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    // Rag-api-ready.
    Http {
        service: "rag-api",
        port: 8000,
        path: "/health",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    // Meilisearch-ready.
    Http {
        service: "meilisearch",
        port: 7700,
        path: "/health",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    // Mongodb-ready.
    ctx.until(
        None,
        "perconaservermongodbs.psmdb.percona.com/mongodb",
        1200,
        |o| field(o, "/status/state", "ready"),
    )
    .await?;
    // Pgvector-ready.
    ctx.until(None, "clusters.postgresql.cnpg.io/rag-db", 600, |o| {
        condition(o, "Ready")
    })
    .await?;
    ctx.postgres(
        "rag-db",
        "rag",
        "SELECT count(*) FROM pg_extension WHERE extname='vector'",
        "1",
        600,
    )
    .await?;
    Ok(())
}

/// The Secret applied before the template.
const SETUP: &str = r"apiVersion: v1
kind: Secret
metadata: {name: e2e-provider}
stringData: {api-key: e2e, OPENAI_API_KEY: e2e}
";
