//! Test data for ghost.

use k8s_openapi::api::core::v1::Secret;
use kube::api::DynamicObject;

use super::TemplateTest;
use crate::checks::{Context, Http, condition, object};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        setup: Some(setup),
        inputs: [
            ("smtpHost".to_owned(), "smtp.example.test".to_owned()),
            ("smtpPort".to_owned(), "587".to_owned()),
            ("smtpSecure".to_owned(), "false".to_owned()),
            ("smtpFrom".to_owned(), "ghost@example.test".to_owned()),
            ("smtpSecret".to_owned(), "e2e-smtp".to_owned()),
        ]
        .into(),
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
    // Mysql-ready.
    ctx.until(
        None,
        "mysqlclusters.moco.cybozu.com/ghost-mysql",
        600,
        |o| condition(o, "Healthy"),
    )
    .await?;
    // Mysql-user-created.
    ctx.ready(None, "job/ghost-mysql-app-setup", 600).await?;
    // Owner-created.
    Http {
        service: "ghost",
        port: 2368,
        path: "/ghost/api/admin/authentication/setup/",
        post: None,
        status: 200,
        contains: "\"status\":true",
    }
    .check(ctx, 60)
    .await?;
    // Setup-refused.
    Http { service: "ghost", port: 2368, path: "/ghost/api/admin/authentication/setup/", post: Some("{\"setup\":[{\"name\":\"Stranger\",\"email\":\"stranger@example.test\",\"password\":\"Stranger-e2e-password-1234\",\"blogTitle\":\"Stranger\"}]}"), status: 403, contains: "" }.check(ctx, 60).await?;
    Ok(())
}

/// The Secret applied before the template.
const SETUP: &str = r"apiVersion: v1
kind: Secret
metadata: {name: e2e-smtp}
stringData: {username: e2e, password: e2e}
";
