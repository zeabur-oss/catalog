## Introduction

[Halo](https://github.com/halo-dev/halo) is a website and blog system with themes and plugins. This template runs Halo behind your domain, with a PostgreSQL database.

## Getting started

1. In Zeabur OSS, open the `halo` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**, for example `halo.example.com`. Visitors see the site there, and the console is at `/console`.
2. The first start creates the super administrator `admin`. There is no setup wizard. Get its password. Open **Variables** and click the eye icon next to `HALO_SECURITY_INITIALIZER_SUPERADMINPASSWORD`. Without Zeabur OSS, read Secret `halo-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret halo-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Open `https://halo.example.com/console` and sign in as `admin` with that password. Then change the password in the console.

## Configuration

### Install a theme

In the console, open Themes, then Theme management at the top right. You can install a theme from the built-in app store, upload a theme package, or download one from a URL. After you install it, select it and click Enable. See [Themes](https://docs.halo.run/guide/use/themes).

### Back up and restore

- `halo-db` — Posts and site settings.
- Volume `halo-data` at `/var/lib/halo` — Attachments, plugins and themes.
- Secret `halo-secrets` — `admin-password` is for initial setup. Keep the current administrator password separately if you changed it.

With Halo running, use **Backup** → **Create backup** in the console. Save the file from `/var/lib/halo/backups` off the disk.

If the browser upload fails, use kubectl to copy the file to `backups`. Then [restore it in Halo](https://docs.halo.run/guide/use/backup).

```sh
kubectl -n <namespace> cp ./<backup file> halo-0:/var/lib/halo/backups/
```

Open a post and check its attachment and theme.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `halo` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs statefulset/halo` and the events with `kubectl -n <namespace> get events --sort-by=.lastTimestamp`.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
