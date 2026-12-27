## Introduction

[Vaultwarden](https://github.com/dani-garcia/vaultwarden) is a password manager that works with Bitwarden apps and browser extensions.

This template runs one Vaultwarden server behind your domain. Sign-up is closed. The administrator invites each person on the admin page, which needs a token that is generated at deploy time.

## Getting started

1. In Zeabur OSS, open the `vaultwarden` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**; it is the domain you entered in the install form.
2. Get the admin token. Open **Variables** and click the eye icon next to `ADMIN_TOKEN`. Without Zeabur OSS, read Secret `vaultwarden-secrets`, key `admin-token`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret vaultwarden-secrets -o jsonpath='{.data.admin-token}' | base64 -d
   ```

3. Open `https://<your domain>/admin` and enter the token.
4. Enter each person’s email address on the admin page. This template has no SMTP server. Send each person the sign-up address yourself.
5. Each invited person opens `https://<your domain>` and registers with the invited email. Then they sign in from the Bitwarden apps, using your domain as the server address.

## Configuration

### Change the admin token

On the service's **Variables** tab, click **Edit**, then **Edit in the secret** below `ADMIN_TOKEN`. Enter a new value for `admin-token`, then click **Add to changes** and **Save**. In the window that opens, click **Restart it too** and apply the changes. The token is the password of the admin page. If you have ever saved settings on the admin page, the token is saved there too and replaces the one in the Secret. In that case, change **Admin token/Argon2 PHC** on the admin page instead. See [Enabling admin page](https://github.com/dani-garcia/vaultwarden/wiki/Enabling-admin-page).

### Close the admin page

Remove `ADMIN_TOKEN` on the service's **Variables** tab and apply the change. If you have never saved settings on the admin page, it is now closed.

If you have, the token is also in `/data/config.json` and the page stays open. Click **Terminal** at the top of the service page, empty the token with this command, then click **Restart**:

```sh
sed -i 's/"admin_token": *"[^"]*"/"admin_token": ""/' /data/config.json
```

### Back up and restore

- Volume `vaultwarden-data` at `/data` — Vault database, attachments, keys and `config.json` if present. Encrypt the backup.
- Secret `vaultwarden-secrets` — `admin-token` opens the admin page unless `config.json` overrides it. It cannot unlock a vault.

Stop `vaultwarden` before copying the disk to avoid an inconsistent SQLite backup.

Use a test account’s master password to unlock an existing vault item.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

In Zeabur OSS, open the `vaultwarden` service. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica keeps restarting, open **Deployments**, then **Events**. If the events show `OOMKilled`, raise **Maximum memory** in **Settings** → **Compute**. See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/).

If the domain or its certificate stays pending, see [Add public domains and HTTPS](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting).

### The admin page asks for the token again

An admin session lasts 20 minutes by default. Enter the token again. See [Enabling admin page](https://github.com/dani-garcia/vaultwarden/wiki/Enabling-admin-page).

### Invited people get no email

This template sets no SMTP server, so Vaultwarden sends no email. Tell each person yourself. They can register with the invited email address.
