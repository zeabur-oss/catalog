//! Test data for cert-manager.

use super::ComponentTest;
use crate::checks::{Context, condition};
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
    // CI has no access to Let's Encrypt.
    // Self signed certificate.
    ctx.apply_custom(SELF_SIGNED_CERTIFICATE).await?;
    ctx.apply_custom(SELF_SIGNED_CERTIFICATE_2).await?;
    ctx.until(Some("catalog-smoke"), "certificate/smoke", 180, |o| {
        condition(o, "Ready")
    })
    .await?;
    Ok(())
}

/// `Issuer` applied for self-signed-certificate.
const SELF_SIGNED_CERTIFICATE: &str = r"apiVersion: cert-manager.io/v1
kind: Issuer
metadata: {name: smoke, namespace: catalog-smoke}
spec: {selfSigned: {}}
";

/// `Certificate` applied for self-signed-certificate.
const SELF_SIGNED_CERTIFICATE_2: &str = r"apiVersion: cert-manager.io/v1
kind: Certificate
metadata: {name: smoke, namespace: catalog-smoke}
spec:
  secretName: smoke-tls
  dnsNames: [smoke.example.test]
  issuerRef: {kind: Issuer, name: smoke}
";
