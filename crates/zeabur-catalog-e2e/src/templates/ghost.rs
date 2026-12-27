//! Test data for ghost.

use k8s_openapi::api::core::v1::Secret;
use kube::api::DynamicObject;

use super::TemplateTest;
use crate::checks::{Context, condition, object};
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
    site(ctx).await?;
    ctx.restart_member("ghost-0").await?;
    site(ctx).await
}

/// Use the same domain and protocol as the Ingress.
async fn site(ctx: &Context<'_>) -> Result {
    ctx.exec("ghost-0", "setup", ["node", "-e", SITE], 60)
        .await?;
    Ok(())
}

/// The Secret applied before the template.
const SETUP: &str = r"apiVersion: v1
kind: Secret
metadata: {name: e2e-smtp}
stringData: {username: e2e, password: e2e}
";

const SITE: &str = r"
const assert = require('node:assert/strict');
const headers = {Host: process.env.DOMAIN, 'X-Forwarded-Host': process.env.DOMAIN, 'X-Forwarded-Proto': 'https', 'Content-Type': 'application/json'};
const request = (path, body) => fetch('http://ghost:2368' + path, {
  headers, method: body ? 'POST' : 'GET', body, redirect: 'manual', signal: AbortSignal.timeout(10000)
});
(async () => {
  const path = '/ghost/api/admin/authentication/setup/';
  const setup = await request(path);
  assert.equal(setup.status, 200);
  assert.equal((await setup.json()).setup[0].status, true);
  const again = await request(path, JSON.stringify({setup: [{name: 'Stranger',
    email: 'stranger@example.test', password: 'Stranger-e2e-password-1234', blogTitle: 'Stranger'}]}));
  assert.equal(again.status, 403);
  const page = await request('/');
  assert.equal(page.status, 200);
  assert((await page.text()).includes(process.env.DOMAIN));
})();
";
