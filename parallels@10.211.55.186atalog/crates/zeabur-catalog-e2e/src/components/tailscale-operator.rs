//! Test data for tailscale-operator.

use zeabur_catalog_engine::inputs::Settings;

use super::ComponentTest;
use crate::checks::Context;
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        settings: Settings {
            releases: std::collections::BTreeMap::new(),
            secrets: [
                (
                    "tailscale/operator-oauth/client_id".to_owned(),
                    "catalog-ci".to_owned(),
                ),
                (
                    "tailscale/operator-oauth/client_secret".to_owned(),
                    "catalog-ci".to_owned(),
                ),
            ]
            .into(),
        },
        // The operator exits without a real Tailscale OAuth client.
        health: false,
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &Context<'_>) -> Result {
    // Crds established.
    ctx.ready(
        None,
        "CustomResourceDefinition/proxyclasses.tailscale.com",
        180,
    )
    .await?;
    ctx.ready(
        None,
        "CustomResourceDefinition/connectors.tailscale.com",
        180,
    )
    .await?;
    Ok(())
}
