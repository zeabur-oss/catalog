## Introduction

[SillyTavern](https://github.com/SillyTavern/SillyTavern) is a chat front end for large language models. It connects to the model APIs you choose and keeps your characters and chats.

This template runs one SillyTavern instance behind your domain. Access is protected by one Basic authentication password that is generated at deploy time. Chats and settings are kept on a volume.

## Getting started

If you set **Secret name**, replace `app-secrets` with that name throughout this guide, including in the commands.

1. In Zeabur OSS, open the `sillytavern` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**; it is the domain you entered in the install form.
2. Your browser asks for a login. The user name is `user`. The password is in Secret `app-secrets`, key `basic-password`. Open **Variables** and click the eye icon next to `SILLYTAVERN_BASICAUTHUSER_PASSWORD`. Without Zeabur OSS, read Secret `app-secrets`, key `basic-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.basic-password}' | base64 -d
   ```

3. There are no separate user accounts. After you sign in, add your model API connection (see Configuration).

## Configuration

### Connect a model API

In the top bar, click API Connections, choose the API type and source, enter your API key and click Connect. See [Quick Start](https://docs.sillytavern.app/usage/quick-start/) and [API Connections](https://docs.sillytavern.app/usage/api-connections/).

### Change the password

On the service's **Variables** tab, click **Edit**, then **Edit in the secret** below `SILLYTAVERN_BASICAUTHUSER_PASSWORD`. Enter a new value for `basic-password`, then click **Add to changes** and **Save**. In the window that opens, click **Restart it too** and apply the changes. Your browser asks for the new password the next time you open the page.

### Back up and restore

- Volume `sillytavern-data` at `/home/node/app/data` — Characters, chats and settings. Keep the other paths on this volume too.
- `/home/node/app/plugins` — Plugins.
- `/home/node/app/public/scripts/extensions/third-party` — Third-party extensions.
- `/home/node/app/backups` — Local backups.
- Secret selected by `secretName` (default `app-secrets`) — The browser login needs `basic-password`.

Open a saved character and check its chats and settings.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

In Zeabur OSS, open the `sillytavern` service. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica keeps restarting, open **Deployments**, then **Events**. If the events show `OOMKilled`, raise **Maximum memory** in **Settings** → **Compute**. See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/).

If the domain or its certificate stays pending, see [Add public domains and HTTPS](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting).

### The browser keeps asking for a login

Use `user` as the user name, and the password from `app-secrets`, key `basic-password`. After a password change, the old saved password no longer works.
