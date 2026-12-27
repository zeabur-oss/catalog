## Introduction

[LangBot](https://github.com/langbot-app/LangBot) is a platform for chat bots that run on large language models. It connects one bot to messaging platforms such as Telegram, Discord, Slack, Lark, DingTalk, WeCom, QQ, and LINE, and answers with the model provider you set up.

This template runs LangBot behind your domain, with a second service that runs plugins. The administrator account is created for you on the first start, so no setup page appears.

## Getting started

1. In Zeabur OSS, open the `langbot` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `langbot.example.com`.
2. Sign in with the administrator email you entered in the install form. The password is the value of key `admin-password`. Get it from the `langbot` service: open **Variables** and click the eye icon next to `ADMIN_PASSWORD`. Without Zeabur OSS, use kubectl:

   ```sh
   kubectl -n <namespace> get secret langbot-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Add a model, create a pipeline, and connect a bot. See Configuration.

Secret `langbot-secrets` also holds `runtime-token`, which the two services use to talk to each other. You do not need it for daily use.

## Configuration

### Add a model and a bot

Sign in and open **Models** to add a model provider and its API key. Then open **Pipelines** to choose how the bot answers, and **Bots** to connect a messaging platform. See the [LangBot docs](https://docs.langbot.app/) for each platform.

### Receive webhooks

Platforms that push messages to LangBot, such as Telegram, Slack, Lark, and WeCom, call a webhook URL on your domain. LangBot shows the full URL on the bot's page. It starts with `https://<your domain>/bots/`.

### Plugins

Plugins run in the `langbot-plugin-runtime` service. An administrator installs them from the plugin market or from a file. A plugin is third-party code, so install only plugins you trust.

The sandbox that some agent tools use needs access to a container runtime. This template turns it off.

### Change the admin password

LangBot reads `admin-password` only at the first start, when it creates the administrator. A later change to the Secret does not change the password. Change it in LangBot after you sign in.

### Back up and restore

- Volume `langbot-data` at `/app/data`, `/app/plugins` — SQLite, settings and plugins.
- Volume `langbot-plugin-runtime-data` at `/app/data/plugins`, `/app/data/plugin-runtime` — Installed plugins and runtime files.
- Secret `langbot-secrets` — Both services need the same `runtime-token` to communicate.

Stop both `langbot` and `langbot-plugin-runtime` for a full backup. A live SQLite copy can be inconsistent.

For an extra copy of `/app/data`, use **Files** on `langbot` while it is running. For a large folder, use kubectl instead.

```sh
kubectl -n <namespace> get pods
kubectl -n <namespace> cp <replica>:/app/data ./langbot-data
```

Open an existing bot and check its installed plugins.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `langbot` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. The replica becomes ready only after the administrator exists. If it is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### Plugins do not load

Open the `langbot-plugin-runtime` service and check that its replica is ready. Then read the **Logs** tab of both services. The `langbot` service logs a connection error when it cannot reach the plugin runtime.

### The bot does not answer

Open the bot in LangBot and check that it is enabled and uses a pipeline with a working model. Then read the **Logs** tab of the `langbot` service for the platform's error.
