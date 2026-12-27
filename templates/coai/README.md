## Introduction

[CoAI](https://github.com/coaidev/coai), formerly ChatNio, is a chat site that puts many model providers behind one interface. Administrators add providers as channels, set prices and quotas, and give users their own API keys.

This template runs CoAI behind your domain, with a MySQL database and a Dragonfly cache. The root account gets a generated password before the site starts, and sign-up is closed.

## Getting started

1. In Zeabur OSS, open the `coai` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `coai.example.com`.
2. Sign in as `root`. The password is the value of key `root-password`. Get it from the `coai` service: open **Variables** and click the eye icon next to `ROOT_PASSWORD`. Without Zeabur OSS, use kubectl:

   ```sh
   kubectl -n <namespace> get secret coai-secrets -o jsonpath='{.data.root-password}' | base64 -d
   ```

3. Open the admin page and add a channel for each model provider. See Configuration.

Secret `coai-secrets` also holds `secret`, which signs sign-in tokens, and `redis-password`, the password of the Dragonfly cache. Secret `coai-mysql-app` holds `password`, the password of the `coai` MySQL user. You do not need them for daily use.

## Configuration

### Add model providers

Sign in as `root` and open **Admin** → **Channels**. Add a channel with the provider's API key and the models it serves. See the [CoAI docs](https://coai.dev/docs) for each provider.

### Let users sign up

The template closes sign-up, so only accounts that root creates can sign in. To open it, go to **Admin** → **System** → **Site Settings** and turn off **Enrollment paused**. To send verification email, also fill in **SMTP Settings** on the same page.

### Change the root password

The template sets `root-password` once, on the first start. A later change to the Secret does not change the password. Change it in CoAI after you sign in.

### Back up and restore

- `coai-mysql` — Database `coai` with users, conversations and quotas.
- Volume `coai-data` at `/config`, `/storage` — `config.yaml` with channel keys, plus uploads.
- Secret `coai-secrets` — Changing `secret` invalidates sign-in tokens.
- Secret `coai-mysql-app` — `password` must match the `coai` database user.

Skip the `coai-dragonfly` cache.

For an extra copy, download `/config` and `/storage` from **Files** while `coai` is running. Encrypt the copy to protect the channel keys.

Open an old conversation and download an attachment.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `coai` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. The replica starts only after the database and the cache take connections. If it is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### root cannot sign in

The setup container sets the password only once per volume. If you changed it in CoAI, use that password. If you lost it, open a terminal in the `coai` service and run `/chat root <new password>` with a password of 6 to 36 characters.

### A model does not answer

Open the channel in **Admin** → **Channels** and check that it is enabled and lists the model. Then read the **Logs** tab of the `coai` service for the provider's error.
