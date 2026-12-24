//! Test data for unleash.

use kube::ResourceExt as _;
use kube::api::ListParams;

use super::TemplateTest;
use crate::checks::{Context, Http, condition};
use crate::{Result, S3};

/// Creates a flag as the administrator and reads it with the generated tokens.
const FLAG: &str = r#"
const base = "http://unleash:4242";
const project = base + "/api/admin/projects/default/features";
const call = async (what, url, expected, options = {}) => {
  const res = await fetch(url, {
    ...options,
    headers: { "content-type": "application/json", ...options.headers },
    signal: AbortSignal.timeout(20_000),
  });
  if (!expected.includes(res.status)) {
    throw new Error(what + " HTTP " + res.status + " " + (await res.text()).slice(0, 200));
  }
  return res;
};
const login = (password, expected) => call("login", base + "/auth/simple/login", expected, {
  method: "POST",
  headers: { "x-forwarded-proto": "https" },
  body: JSON.stringify({ username: "admin", password }),
});
(async () => {
  await login("unleash4all", [401]);
  const session = await login(process.env.UNLEASH_DEFAULT_ADMIN_PASSWORD, [200]);
  const cookie = session.headers.getSetCookie().map((c) => c.split(";")[0]).join("; ");
  const admin = { cookie, "x-forwarded-proto": "https" };
  await call("create", project, [201], { method: "POST", headers: admin, body: JSON.stringify({ name: "e2e", type: "release" }) });
  await call("strategy", project + "/e2e/environments/development/strategies", [200], {
    method: "POST", headers: admin, body: JSON.stringify({ name: "default" }) });
  await call("enable", project + "/e2e/environments/development/on", [200], { method: "POST", headers: admin });
  const read = async (path, token) => {
    const deadline = Date.now() + 60_000;
    for (;;) {
      const res = await call(path, base + path, [200], { headers: { authorization: token } });
      const body = await res.json();
      const flag = (body.features ?? body.toggles).find((f) => f.name === "e2e");
      if (flag?.enabled) return;
      if (Date.now() > deadline) throw new Error(path + " does not return the flag");
      await new Promise((resolve) => setTimeout(resolve, 1000));
    }
  };
  await read("/api/client/features", process.env.INIT_BACKEND_API_TOKENS);
  await read("/api/frontend", process.env.INIT_FRONTEND_API_TOKENS);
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
    // Postgresql-ready.
    ctx.until(None, "clusters.postgresql.cnpg.io/unleash-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Token-required.
    Http {
        service: "unleash",
        port: 4242,
        path: "/api/client/features",
        post: None,
        status: 401,
        contains: "",
    }
    .check(ctx, 600)
    .await?;
    // Flag-reaches-both-tokens.
    let pod = ctx
        .pods()
        .list(&ListParams::default().labels("app.kubernetes.io/name=unleash"))
        .await?
        .items
        .into_iter()
        .next()
        .ok_or("unleash has no Pod")?;
    let output = ctx
        .exec(&pod.name_any(), "unleash", ["node", "-e", FLAG], 180)
        .await?;
    if output.trim() != "ok" {
        return Err(format!("unexpected flag check output {output:?}").into());
    }
    Ok(())
}
