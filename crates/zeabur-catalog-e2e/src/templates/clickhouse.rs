//! Test data for clickhouse.

use super::TemplateTest;
use crate::checks::{Context, Http};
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
    // Password-required.
    Http {
        service: "clickhouse",
        port: 8123,
        path: "/?query=SELECT%201",
        post: None,
        status: 401,
        contains: "Authentication failed",
    }
    .check(ctx, 600)
    .await?;
    // Table-written-and-read-over-the-service.
    let query = "clickhouse-client --host clickhouse --multiquery --query \"\
                 CREATE TABLE e2e (id UInt32) ENGINE = MergeTree ORDER BY id; \
                 INSERT INTO e2e SELECT number FROM numbers(1000); \
                 SELECT sum(id) FROM e2e; \
                 DROP TABLE e2e\"";
    let sum = ctx
        .exec("clickhouse-0", "clickhouse", ["sh", "-c", query], 120)
        .await?;
    if sum.trim() != "499500" {
        return Err(format!("ClickHouse summed to {sum:?}").into());
    }
    Ok(())
}
