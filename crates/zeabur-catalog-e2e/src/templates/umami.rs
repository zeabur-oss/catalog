//! Test data for umami.

use super::TemplateTest;
use crate::checks::{Context, Http, condition};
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
    // Postgresql-ready.
    ctx.until(None, "clusters.postgresql.cnpg.io/umami-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Umami-ready.
    Http {
        service: "umami",
        port: 3000,
        path: "/api/heartbeat",
        post: None,
        status: 200,
        contains: "\"ok\":true",
    }
    .check(ctx, 600)
    .await?;
    // Authentication-required.
    Http {
        service: "umami",
        port: 3000,
        path: "/api/websites",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    let pod = ctx.app_pod("umami").await?;
    ctx.exec(&pod, "umami", ["node", "-e", WRITE], 60).await?;
    ctx.postgres(
        "umami-db",
        "umami",
        "SELECT url_path FROM website_event WHERE url_path = '/catalog-checkout' LIMIT 1",
        "/catalog-checkout",
        120,
    )
    .await
}

const WRITE: &str = r"
const assert = require('node:assert/strict');
const headers = {'Content-Type': 'application/json', 'User-Agent': 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36'};
async function send(path, body) {
  const response = await fetch('http://umami:3000/api/' + path, {
    method: 'POST', headers, body: JSON.stringify(body), signal: AbortSignal.timeout(10000)
  });
  assert(response.ok, path + ' returned ' + response.status);
  return response.json();
}
(async () => {
  const {token} = await send('auth/login', {username: 'admin', password: process.env.ADMIN_PASSWORD});
  headers.Authorization = 'Bearer ' + token;
  const domain = 'checkout.example.test';
  const {id} = await send('websites', {name: 'Checkout', domain});
  assert(id);
  delete headers.Authorization;
  await send('send', {type: 'event', payload: {website: id, hostname: domain,
    url: '/catalog-checkout', language: 'en-US', screen: '1280x720', title: 'Checkout'}});
})();
";
