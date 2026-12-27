## Introduction

[HedgeDoc](https://hedgedoc.org/) is an editor for Markdown notes in the browser. Several people can write in the same note at once, and you share a finished note as a page with one link.

This template runs HedgeDoc behind your domain, with notes in PostgreSQL and uploaded images on a volume. Your account exists after the install, and visitors cannot register.

## Getting started

1. In Zeabur OSS, open the `hedgedoc` service. When **Overview** shows its replica as ready, the site is up. Its domain is on the **Networking** tab under **Public domains**, for example `docs.example.com`.
2. Get your password. Open **Variables** and click the eye icon next to `FIRST_USER_PASSWORD`. Without Zeabur OSS, read Secret `hedgedoc-secrets`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret hedgedoc-secrets -o jsonpath='{.data.password}' | base64 -d
   ```
3. Open the domain, click **Sign In**, and enter the email from the install form and this password.
4. Click **New note** and write in the left half. For example:

   ```markdown
   # Team handbook

   Welcome to the team.
   ```

   The right half shows the result. HedgeDoc saves while you type.
5. Click **Publish** at the top. The page that opens is the published note, and you can send its address to anyone.

Anyone with the link can read a new note, and people with an account can edit it. To change that, click **EDITABLE** at the top right of the note and choose who may read and edit.

## Configuration

### Add a person

Open the `hedgedoc` service, click **Terminal** at the top of the page, and run this with the person's email:

```sh
bin/manage_users --add alice@example.com
```

Type a password when it asks, and send it to the person yourself, because HedgeDoc sends no mail. The person can sign in at once. Without Zeabur OSS, put `kubectl -n <namespace> exec -it deployment/hedgedoc --` in front of the command.

### Change a password

HedgeDoc has no page for this. Run this command in **Terminal** and type the new password:

```sh
bin/manage_users --reset you@example.com
```

The value in `hedgedoc-secrets` only creates the first account, so a restart does not bring the old password back. `bin/manage_users --del` removes an account.

### Sign in with GitHub, Google or your company account

HedgeDoc also accepts sign-in through GitHub, GitLab, Google, LDAP, SAML and OAuth 2.0. Add the variables of the provider on the **Variables** tab. See [Configuration](https://docs.hedgedoc.org/configuration/) in the HedgeDoc docs.

### Back up the data

Notes and accounts are in the `hedgedoc-db` database. In the project, open `hedgedoc-db`. Under **Backups**, set up S3 backups. To get a file instead, click **More** → **Export**. Uploaded images are on the volume `hedgedoc-uploads`, which a database backup does not contain. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.

## Troubleshooting

### The page shows 502 or does not load

Open the `hedgedoc` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. On the first start it waits for the database, which takes about a minute. If the replica is not ready, open **Deployments** and switch to **Events**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs deployment/hedgedoc` and the events with `kubectl -n <namespace> get events --sort-by=.lastTimestamp`.

### Sign-in fails with "Invalid email or password"

The first account has the email from the install form. If you changed its password, the one in `hedgedoc-secrets` no longer works. Set a new one with `bin/manage_users --reset` as described above.

### The page looks broken or the editor does not connect

HedgeDoc builds its links from the variable `CMD_DOMAIN`, so it works only on that domain. If you changed the domain of the service, set `CMD_DOMAIN` to the new one on the **Variables** tab.
