//! Test data for hedgedoc.

use k8s_openapi::api::core::v1::Secret;
use kube::api::ListParams;
use kube::{Api, ResourceExt as _};

use super::TemplateTest;
use crate::checks::{Context, Http, condition};
use crate::{Result, S3};

/// Writes a note as the first user and reads its published page as a guest.
const NOTE: &str = r##"
const base = "http://hedgedoc:3000";
const call = async (what, path, expected, options = {}) => {
  const res = await fetch(base + path, {
    redirect: "manual",
    ...options,
    headers: { "x-forwarded-proto": "https", ...options.headers },
    signal: AbortSignal.timeout(20_000),
  });
  if (!expected.includes(res.status)) {
    throw new Error(what + " HTTP " + res.status + " " + (await res.text()).slice(0, 200));
  }
  return res;
};
const form = (values) => ({ method: "POST", body: new URLSearchParams(values) });
const cookies = (res) => res.headers.getSetCookie().map((c) => c.split(";")[0]).join("; ");
const markdown = (cookie) => ({
  method: "POST",
  headers: { "content-type": "text/markdown", ...(cookie && { cookie }) },
  body: "# e2e\n\nwritten by the test",
});
(async () => {
  await call("register", "/register", [404], form({ email: "stranger@example.test", password: "Stranger-e2e-1234" }));
  const guest = await call("guest note", "/new", [302, 403], markdown());
  if (guest.status === 302 && /\/[\w-]{20,}$/.test(guest.headers.get("location"))) throw new Error("a guest created a note");
  const session = await call("login", "/login", [302], form({
    email: "owner@example.test",
    password: process.argv[1],
  }));
  const cookie = cookies(session);
  const me = await (await call("me", "/me", [200], { headers: { cookie } })).json();
  if (me.status !== "ok") throw new Error("the first user cannot sign in");
  const created = await call("create", "/new", [302], markdown(cookie));
  const note = new URL(created.headers.get("location")).pathname;
  const published = await call("publish", note + "/publish", [302]);
  const page = await call("page", new URL(published.headers.get("location")).pathname, [200]);
  if (!(await page.text()).includes("written by the test")) throw new Error("the published page has no text");
  console.log("ok");
})().catch((error) => { console.error(error.message); process.exit(1); });
"##;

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
    ctx.until(None, "clusters.postgresql.cnpg.io/hedgedoc-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Hedgedoc-ready.
    Http {
        service: "hedgedoc",
        port: 3000,
        path: "/_health",
        post: None,
        status: 200,
        contains: "true",
    }
    .check(ctx, 600)
    .await?;
    // Note-written-and-published.
    let secrets = Api::<Secret>::namespaced(ctx.cluster.client().clone(), &ctx.namespace);
    let password = secrets
        .get("hedgedoc-secrets")
        .await?
        .data
        .and_then(|mut data| data.remove("password"))
        .ok_or("hedgedoc-secrets has no password")?;
    let password = String::from_utf8(password.0)?;
    let pod = ctx
        .pods()
        .list(&ListParams::default().labels("app.kubernetes.io/name=hedgedoc"))
        .await?
        .items
        .into_iter()
        .next()
        .ok_or("hedgedoc has no Pod")?;
    let output = ctx
        .exec(
            &pod.name_any(),
            "hedgedoc",
            ["node", "-e", NOTE, &password],
            120,
        )
        .await?;
    if output.trim() != "ok" {
        return Err(format!("unexpected note check output {output:?}").into());
    }
    Ok(())
}
