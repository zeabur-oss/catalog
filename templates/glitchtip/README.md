## Introduction

[GlitchTip](https://glitchtip.com/) collects the errors of your apps. It works with the Sentry SDKs, so an app that already uses Sentry only needs another address. It groups equal errors into one issue, shows slow requests and can check whether your sites are up.

This template runs one GlitchTip behind your domain, with its own PostgreSQL database managed by the CloudNativePG operator. The database appears in your project as `glitchtip-db`. The administrator account exists from the start and nobody can sign up.

## Getting started

1. In Zeabur OSS, open the `glitchtip` service. When **Overview** shows its replica as ready, GlitchTip is up. The first start takes one or two minutes, because the database comes first. Its domain is on the **Networking** tab under **Public domains**.
2. Get the password of the administrator. Open **Variables** and click the eye icon next to `ADMIN_PASSWORD`. Without Zeabur OSS, read Secret `glitchtip-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret glitchtip-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Open the domain and sign in with the email address from the install form and this password.
4. Create an organization, for example with the name of your company, then a project under **Projects**. Click **New team** to give it a team, and choose the platform of your app. GlitchTip then shows the address for your app, the DSN:

   ```
   https://<key>@glitchtip.example.com/1
   ```

5. Give the DSN to the Sentry SDK of your app. For Node.js:

   ```sh
   npm install @sentry/node
   ```

   ```js
   const Sentry = require("@sentry/node");

   Sentry.init({ dsn: process.env.SENTRY_DSN });
   Sentry.captureException(new Error("Hello from my app"));
   ```

   Set `SENTRY_DSN` to the DSN in the variables of your app. The error is under **Issues** after a few seconds.

For other languages, see [SDK documentation](https://glitchtip.com/sdkdocs).

## Configuration

### Send alerts by mail

GlitchTip sends no mail until it has a mail server. Open the **Variables** tab of the `glitchtip` service and add these variables with the values of your mail provider:

```sh
EMAIL_HOST=smtp.example.com
EMAIL_PORT=587
EMAIL_USE_TLS=true
EMAIL_HOST_USER=your-user
EMAIL_HOST_PASSWORD=your-password
DEFAULT_FROM_EMAIL=glitchtip@example.com
```

For port 465, use `EMAIL_USE_SSL=true` instead of `EMAIL_USE_TLS=true`. Then add an alert in the settings of your project.

### Add another person

Sign-up is closed, so create the account first. Open `/admin/` on your domain, click **Add** next to **Users**, and enter the email address and a password. Then click **Add** next to **Organization users**, and choose the user, your organization and a role. The person can sign in at once.

### Keep events for longer or shorter

GlitchTip deletes events after 90 days. To change this, add the variable `GLITCHTIP_RETENTION_DAYS`, for example with `30`.

### Back up and restore

- `glitchtip-db` — The `glitchtip` database holds projects, issues, queued work and cache entries.
- Volume `glitchtip-uploads` at `/code/uploads` — Uploaded files.
- Secret `glitchtip-secrets` — Changing `secret-key` invalidates existing signatures.

Keep `glitchtip` stopped until the database is restored. Startup can create an administrator in an empty database.

Sign in to an existing project and open an old issue and a saved upload.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### No error arrives in GlitchTip

Check that the DSN in your app is the one in the project settings and that its address is your domain. From the machine of your app, `https://<your domain>/_health/` must answer `ok`. An app that ends at once must wait for the SDK, for example with `await Sentry.flush(2000)`.

### GlitchTip does not become ready after the install

GlitchTip waits for its database. Open `glitchtip-db` in the project and check that **Overview** shows it as ready.

### The page shows 502 or does not load

Open the `glitchtip` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
