//! Test data for external-secrets.

use k8s_openapi::api::core::v1::Secret;

use super::ComponentTest;
use crate::checks::{Context, condition, typed};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..ComponentTest::default()
    }
}

/// Exercises the installed component.
async fn check(ctx: &mut Context<'_>) -> Result {
    // Ready.
    ctx.all(Some("external-secrets"), "certificate", "", 180, |o| {
        condition(o, "Ready")
    })
    .await?;
    ctx.ready(Some("external-secrets"), "deployment/external-secrets", 180)
        .await?;
    ctx.ready(
        Some("external-secrets"),
        "deployment/external-secrets-webhook",
        180,
    )
    .await?;
    // Fake store sync.
    ctx.apply_custom(FAKE_STORE_SYNC).await?;
    ctx.apply_custom(FAKE_STORE_SYNC_2).await?;
    ctx.until(Some("catalog-smoke"), "secretstore/smoke", 180, |o| {
        condition(o, "Ready")
    })
    .await?;
    ctx.until(Some("catalog-smoke"), "externalsecret/smoke", 180, |o| {
        condition(o, "Ready")
    })
    .await?;
    ctx.until(Some("catalog-smoke"), "secret/smoke", 180, |o| {
        typed::<Secret>(o, |x| {
            x.data
                .and_then(|mut data| data.remove("value"))
                .is_some_and(|value| value.0 == b"synced")
        })
    })
    .await?;
    Ok(())
}

/// `SecretStore` applied for fake-store-sync.
const FAKE_STORE_SYNC: &str = r"apiVersion: external-secrets.io/v1
kind: SecretStore
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  provider:
    fake:
      data:
        - key: smoke
          value: synced
";

/// `ExternalSecret` applied for fake-store-sync.
const FAKE_STORE_SYNC_2: &str = r"apiVersion: external-secrets.io/v1
kind: ExternalSecret
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  refreshInterval: 1m
  secretStoreRef: {kind: SecretStore, name: smoke}
  target: {name: smoke}
  data:
    - secretKey: value
      remoteRef: {key: smoke}
";
