//! Test data for mysql.

use super::TemplateTest;
use crate::checks::{Context, condition};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Exercises the installed template.
async fn check(ctx: &Context<'_>) -> Result {
    // Cluster-healthy.
    ctx.until(None, "mysqlclusters.moco.cybozu.com/mysql", 600, |o| {
        condition(o, "Healthy")
    })
    .await?;
    // App-user-created.
    ctx.ready(None, "job/mysql-app-setup", 600).await?;
    Ok(())
}
