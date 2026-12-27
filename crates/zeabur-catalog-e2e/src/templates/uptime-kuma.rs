//! Test data for uptime-kuma.

use super::TemplateTest;
use crate::checks::{Context, Http};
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
    Http {
        service: "uptime-kuma",
        port: 3001,
        path: "/dashboard",
        post: None,
        status: 200,
        contains: "Uptime Kuma",
    }
    .check(ctx, 120)
    .await?;
    ctx.exec(
        "uptime-kuma-0",
        "uptime-kuma",
        ["node", "-e", LOGIN, "change"],
        60,
    )
    .await?;
    ctx.restart_member("uptime-kuma-0").await?;
    ctx.exec(
        "uptime-kuma-0",
        "uptime-kuma",
        ["node", "-e", LOGIN, "verify"],
        60,
    )
    .await?;
    Ok(())
}

const LOGIN: &str = r"
const socket = require('socket.io-client').io('http://uptime-kuma:3001');
const first = process.env.INITIAL_ADMIN_PASSWORD;
const changed = first + '2';
const change = process.argv[1] === 'change';
setTimeout(() => process.exit(1), 45000);
socket.once('info', () => socket.emit('needSetup', needed => {
  if (needed !== false) process.exit(1);
  socket.emit('login', {username: 'admin', password: change ? first : changed}, result => {
    if (!result?.ok) process.exit(1);
    if (!change) process.exit(0);
    socket.emit('changePassword', {currentPassword: first, newPassword: changed},
      answer => process.exit(answer?.ok ? 0 : 1));
  });
}));
";
