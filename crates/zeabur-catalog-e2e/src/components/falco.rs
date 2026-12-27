//! Report objects must survive a Falco reinstall.

use super::ComponentTest;
use crate::checks::Context;
use crate::{Result, S3};

pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        reinstall: Some(|_| Box::pin(async { Ok(()) })),
        ..ComponentTest::default()
    }
}

async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.chart("falco", "daemonset/falco").await?;
    for kind in ["PolicyReport", "ClusterPolicyReport"] {
        ctx.apply_custom(&format!(
            "apiVersion: wgpolicyk8s.io/v1alpha2
kind: {kind}
metadata: {{name: catalog-e2e}}
results: []
"
        ))
        .await?;
    }
    Ok(())
}
