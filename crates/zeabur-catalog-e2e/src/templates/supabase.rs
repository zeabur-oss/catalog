//! Test data for supabase.

use kube::ResourceExt;
use kube::api::ListParams;

use super::TemplateTest;
use crate::checks::{Context, Http};
use crate::{Result, S3};

/// Calls the gateway from Studio with the signed keys.
const API: &str = r#"
const fs = require("fs");
const anon = fs.readFileSync("/keys/anon-key", "utf8");
const service = fs.readFileSync("/keys/service-role-key", "utf8");
const deadline = Date.now() + 60_000;
const call = async (path, key, expected) => {
  const send = () => fetch("http://supabase:8000" + path, { headers: { apikey: key, authorization: "Bearer " + key } });
  let res = await send();
  // A Pod can be Ready before its Service routes to it: the gateway answers 503 until then.
  while (res.status === 503 && Date.now() < deadline) {
    await new Promise((resolve) => setTimeout(resolve, 500));
    res = await send();
  }
  const body = await res.text();
  if (res.status !== expected) throw new Error(path + " HTTP " + res.status + " " + body.slice(0, 200));
  return body;
};
(async () => {
  await call("/auth/v1/health", anon, 200);
  await call("/auth/v1/settings", anon, 200);
  await call("/rest/v1/", anon, 403);
  await call("/rest/v1/", service, 200);
  const missing = await call("/rest/v1/e2e_missing", anon, 404);
  if (!missing.includes("PGRST205")) throw new Error("PostgREST did not answer for anon");
  await call("/storage/v1/bucket", service, 200);
  const tables = await call("/pg/tables?included_schemas=auth", service, 200);
  if (!tables.includes("\"users\"")) throw new Error("postgres-meta lists no auth.users");
  await call("/pg/tables", anon, 403);
  console.log("ok");
})().catch((error) => { console.error(error.message); process.exit(1); });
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
    // Studio-requires-password.
    Http {
        service: "supabase",
        port: 8000,
        path: "/project/default",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 900)
    .await?;
    // Api-requires-key.
    Http {
        service: "supabase",
        port: 8000,
        path: "/rest/v1/",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 120)
    .await?;
    // Signed-keys-reach-every-api.
    let pod = ctx
        .pods()
        .list(&ListParams::default().labels("app.kubernetes.io/name=supabase-studio"))
        .await?
        .items
        .into_iter()
        .next()
        .ok_or("supabase-studio has no Pod")?;
    let output = ctx
        .exec(&pod.name_any(), "studio", ["node", "-e", API], 120)
        .await?;
    if output.trim() != "ok" {
        return Err(format!("unexpected API check output {output:?}").into());
    }
    Ok(())
}
