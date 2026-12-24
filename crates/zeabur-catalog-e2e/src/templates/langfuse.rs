//! Test data for langfuse.

use kube::ResourceExt as _;
use kube::api::ListParams;

use super::TemplateTest;
use crate::checks::{Context, Http, condition};
use crate::{Result, S3};

/// Sends a span with the API keys and reads it back. On the way it passes
/// the file storage, the queue, the worker and `ClickHouse`.
const TRACE: &str = r"
const base = 'http://localhost:3000/api/public';
const key = process.env.LANGFUSE_INIT_PROJECT_PUBLIC_KEY + ':' + process.env.LANGFUSE_INIT_PROJECT_SECRET_KEY;
const headers = { 'content-type': 'application/json', authorization: 'Basic ' + Buffer.from(key).toString('base64') };
const now = Date.now();
const span = {
  traceId: '0af7651916cd43dd8448eb211c80319c', spanId: 'b7ad6b7169203331', name: 'e2e-span', kind: 1,
  startTimeUnixNano: `${now - 1000}000000`, endTimeUnixNano: `${now}000000`,
};
const scope = { name: 'langfuse-sdk', version: '4.0.0' };
(async () => {
  const sent = await fetch(`${base}/otel/v1/traces`, {
    method: 'POST', headers, body: JSON.stringify({ resourceSpans: [{ resource: { attributes: [] }, scopeSpans: [{ scope, spans: [span] }] }] }),
  });
  if (!sent.ok) throw new Error(`send: ${sent.status} ${await sent.text()}`);
  for (;;) {
    const body = await (await fetch(`${base}/v2/observations?limit=10`, { headers })).text();
    if (body.includes('e2e-span')) return;
    await new Promise((r) => setTimeout(r, 2000));
  }
})().catch((e) => { console.error(e); process.exit(1); });
";

/// Connects to a port that asks for no password. An open port fails the test.
const CLOSED_PORT: &str = r"
const [host, port] = process.argv.slice(1);
const s = require('node:net').connect({ host, port, timeout: 5000 });
s.on('connect', () => { console.error(`${host}:${port} is open`); process.exit(1); });
s.on('timeout', () => process.exit(0)).on('error', () => process.exit(0));
";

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
    ctx.until(None, "clusters.postgresql.cnpg.io/langfuse-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Migrations-done.
    Http {
        service: "langfuse",
        port: 3000,
        path: "/api/public/ready",
        post: None,
        status: 200,
        contains: "",
    }
    .check(ctx, 900)
    .await?;
    // Api-requires-key.
    Http {
        service: "langfuse",
        port: 3000,
        path: "/api/public/projects",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 60)
    .await?;
    // Signup-closed.
    Http {
        service: "langfuse",
        port: 3000,
        path: "/api/auth/signup",
        post: Some(r#"{"name":"E2E","email":"visitor@example.test","password":"Visitor-pass-1"}"#),
        status: 422,
        contains: "Sign up is disabled",
    }
    .check(ctx, 60)
    .await?;
    // Trace-stored.
    let pod = ctx
        .pods()
        .list(&ListParams::default().labels("app.kubernetes.io/name=langfuse"))
        .await?
        .items
        .into_iter()
        .next()
        .ok_or("langfuse has no Pod")?;
    ctx.exec(&pod.name_any(), "langfuse", ["node", "-e", TRACE], 300)
        .await?;
    // Passwordless-ports-closed.
    for (name, port) in [("langfuse-dragonfly-0", "9999"), ("langfuse-s3-0", "18333")] {
        let ip = ctx.pods().get(name).await?.status.and_then(|s| s.pod_ip);
        let ip = ip.ok_or_else(|| format!("{name} has no address"))?;
        ctx.exec(
            &pod.name_any(),
            "langfuse",
            ["node", "-e", CLOSED_PORT, &ip, port],
            60,
        )
        .await?;
    }
    Ok(())
}
