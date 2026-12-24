//! Test data for keycloak.

use kube::ResourceExt as _;
use kube::api::ListParams;

use super::TemplateTest;
use crate::checks::{Context, Http, condition};
use crate::{Result, S3};

/// Signs in with the admin CLI and creates a realm.
const REALM: &str = r#"
set -e
cli="/opt/keycloak/bin/kcadm.sh"
login() { $cli config credentials --config /tmp/e2e.config --server http://localhost:8080 --realm master --user admin --password "$1"; }
if login wrong 2>/dev/null; then echo "a wrong password was accepted"; exit 1; fi
login "$KC_BOOTSTRAP_ADMIN_PASSWORD"
$cli create realms --config /tmp/e2e.config -s realm=e2e -s enabled=true
"#;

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
    ctx.until(None, "clusters.postgresql.cnpg.io/keycloak-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Admin-api-requires-token.
    Http {
        service: "keycloak",
        port: 8080,
        path: "/admin/realms",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 900)
    .await?;
    // Realm-created.
    let pod = ctx
        .pods()
        .list(&ListParams::default().labels("app.kubernetes.io/name=keycloak"))
        .await?
        .items
        .into_iter()
        .next()
        .ok_or("keycloak has no Pod")?;
    ctx.exec(&pod.name_any(), "keycloak", ["bash", "-c", REALM], 180)
        .await?;
    // Issuer-uses-the-domain.
    Http {
        service: "keycloak",
        port: 8080,
        path: "/realms/e2e/.well-known/openid-configuration",
        post: None,
        status: 200,
        contains: "\"issuer\":\"https://",
    }
    .check(ctx, 60)
    .await?;
    Ok(())
}
