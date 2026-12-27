## Introduction

[OpenList](https://github.com/OpenListTeam/OpenList) lists files from many storage providers in one web page and serves them over WebDAV. This template uses the all-in-one image, which includes FFmpeg and Aria2.

This template runs one OpenList instance behind your domain. The administrator password and the Aria2 password are generated at deploy time.

## Getting started

1. In Zeabur OSS, open the `openlist` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**; it is the domain you entered in the install form.
2. Sign in as `admin`. Open **Variables** and click the eye icon next to `OPENLIST_ADMIN_PASSWORD`. Without Zeabur OSS, read Secret `openlist-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret openlist-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

   OpenList sets this password again at every restart, so a password changed in the web page is lost. To change it, edit the Secret and restart (see Configuration).
3. For offline downloads, the Aria2 token is in the same Secret, key `aria2-password`. On **Variables**, it is `ARIA2_RPC_SECRET`. With kubectl:

   ```sh
   kubectl -n <namespace> get secret openlist-secrets -o jsonpath='{.data.aria2-password}' | base64 -d
   ```

   In the Aria2 settings, enter `http://127.0.0.1:6800/jsonrpc` as the endpoint and this value as the token.

## Configuration

### Change the administrator password

On the service's **Variables** tab, click **Edit**, then **Edit in the secret** below `OPENLIST_ADMIN_PASSWORD`. Enter a new value for `admin-password`, then click **Add to changes** and **Save**. In the window that opens, click **Restart it too** and apply the changes.

### Use offline downloads

Open the management page, go to Settings, then Other, and set a temporary folder. Then enter the Aria2 endpoint and token from Getting started. See [Offline download](https://doc.oplist.org/guide/advanced/offline-download).

### Protect a folder with a password

Add a meta record for the path and set its password. Check "Apply to sub folder" if the password must cover subfolders. The password does not apply to WebDAV access. See [Meta](https://doc.oplist.org/guide/advanced/meta).

### Back up and restore

- Volume `openlist-data` at `/opt/openlist/data` — SQLite settings and credentials, `downloads` and `aria2/session`.
- Secret `openlist-secrets` — `admin-password` resets the login at startup. `aria2-password` authorizes downloads.

Back up remote files with each provider. Stop `openlist` before copying SQLite to avoid an inconsistent copy.

Keep downloads paused and open a known file on the restored storage.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

In Zeabur OSS, open the `openlist` service. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica keeps restarting, open **Deployments**, then **Events**. If the events show `OOMKilled`, raise **Maximum memory** in **Settings** → **Compute**. See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/).

If the domain or its certificate stays pending, see [Add public domains and HTTPS](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting).
