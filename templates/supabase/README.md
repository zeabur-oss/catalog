## Introduction

[Supabase](https://github.com/supabase/supabase) is an open source Postgres development platform. It gives a PostgreSQL database a REST API, user sign-in, realtime updates, file storage and Studio, a dashboard to manage it all.

This template runs the services of the official [Docker setup](https://supabase.com/docs/guides/self-hosting/docker) behind your domain. The `supabase` service is the API gateway. It serves the API under `/rest/v1`, `/auth/v1`, `/realtime/v1` and `/storage/v1`, and Studio at the root of the domain. Behind it run `supabase-db` (the Supabase build of PostgreSQL), `supabase-auth`, `supabase-rest`, `supabase-realtime`, `supabase-storage`, `supabase-meta` and `supabase-studio`.

### Before you install

The services request about 0.7 CPU and 1.5 GiB of memory together, and can use up to 11 CPUs and 7 GiB at peak. Plan for at least 2 CPUs and 4 GiB free on the cluster. The template also creates three volumes, 10 GiB for the database, 10 GiB for uploaded files and 1 GiB for saved SQL snippets.

The template leaves out Edge Functions, the Logflare analytics and log pipeline, image transformation and the Supavisor connection pooler. Logflare alone needs its own database and more memory than the rest of the stack, and Studio works without it, so the Logs pages in Studio stay empty. Apps reach the database through the API. To connect to PostgreSQL directly, use a port forward, as Configuration shows.

## Getting started

1. In Zeabur OSS, open the `supabase` service. When **Overview** shows its replica as ready, the gateway is up. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `supabase.example.com`. The other services take a minute or two longer on the first start, while the database runs its first-start scripts.
2. Open the domain to sign in to Studio. The user is `supabase`. Get the password from the `supabase` service: open **Variables** and click the eye icon next to `DASHBOARD_PASSWORD`. Without Zeabur OSS, read it with kubectl:

   ```sh
   kubectl -n <namespace> get secret supabase-secrets -o jsonpath='{.data.dashboard-password}' | base64 -d
   ```

3. Get the API keys for your app. In Studio, open **Project Settings** → **API Keys**. The `anon` key is for browsers and apps. The `service_role` key skips Row Level Security, so keep it on servers only. Without Studio, read them from the gateway with kubectl:

   ```sh
   kubectl -n <namespace> exec deploy/supabase -- cat /keys/anon-key
   kubectl -n <namespace> exec deploy/supabase -- cat /keys/service-role-key
   ```

   Point the Supabase client libraries at `https://<your domain>` with the `anon` key.

4. Secret `supabase-secrets` holds every password and key the template generated. `jwt-secret` signs the API keys and user sessions. `postgres-password` is the password of the database roles. `secret-key-base`, `realtime-db-enc-key` and `release-cookie` belong to Realtime, `pg-meta-crypto-key` to postgres-meta, and `s3-access-key-id` and `s3-access-key-secret` to the S3 endpoint of Storage. Keep a copy of `jwt-secret` and `postgres-password` in a safe place.

## Configuration

### Turn on Row Level Security

Every table in the `public` schema is reachable through the API with the `anon` key, which is public. Turn on Row Level Security for each table and write policies that say who can read and change which rows. Studio's table editor turns it on for new tables by default. See [Row Level Security](https://supabase.com/docs/guides/database/postgres/row-level-security) in the Supabase docs.

### Send sign-up email

Email sign-up is on, but no mail server is set, so Supabase cannot send confirmation mail and new users cannot confirm their address. Open **Variables** on the `supabase-auth` service, click **Edit** and add `GOTRUE_SMTP_HOST`, `GOTRUE_SMTP_PORT`, `GOTRUE_SMTP_USER`, `GOTRUE_SMTP_PASS`, `GOTRUE_SMTP_ADMIN_EMAIL` and `GOTRUE_SMTP_SENDER_NAME`. Click **Save** and confirm. The service restarts by itself. To close sign-up instead, set `GOTRUE_DISABLE_SIGNUP` to `true`. See [Configuring SMTP](https://supabase.com/docs/guides/self-hosting/docker#configuring-an-email-server) in the Supabase docs.

### Change the Studio password

Open **Variables** on the `supabase` service, click **Edit**, then **Edit in the secret** below `DASHBOARD_PASSWORD`. Enter a new value for `dashboard-password`, then click **Add to changes** and **Save**. In the window that opens, click **Save values**. Then click **Restart** at the top of the `supabase` service page.

### Change the JWT secret

Changing `jwt-secret` changes the `anon` and `service_role` keys and signs every user out. Enter a new value for `jwt-secret` in `supabase-secrets`, then restart `supabase-auth`, `supabase-rest`, `supabase-realtime`, `supabase-storage`, `supabase-studio` and `supabase`, and give your apps the new `anon` key. Use at least 32 characters.

### Connect to PostgreSQL

The database has no public port. Forward it to your machine with kubectl and connect as `postgres` with `postgres-password`:

```sh
kubectl -n <namespace> port-forward svc/supabase-db 5432:5432
psql 'postgres://postgres@127.0.0.1:5432/postgres'
```

### Back up and restore

- Volume `supabase-db` at `/var/lib/postgresql` — PostgreSQL data and custom settings in `/var/lib/postgresql/config`.
- Volume `supabase-storage` at `/var/lib/storage` — Uploads. With `STORAGE_BACKEND` set to `file`, skip `GLOBAL_S3_BUCKET`.
- Volume `supabase-studio` at `/app/snippets` — Saved SQL snippets.
- Secret `supabase-secrets` — `jwt-secret` verifies tokens. Realtime and Postgres Meta need `realtime-db-enc-key`, `secret-key-base` and `pg-meta-crypto-key` to read protected data.

Stop Supabase during the backup so the files and database match:

1. On `supabase-storage` and `supabase-studio`, open **Settings** → **Backups**. Click **Back up this disk** for each disk. You do this once, and it needs K8up. See [Set up disk backups](https://oss.zeabur.com/docs/zeabur/configure/volumes/#set-up-disk-backups).
2. Pause client requests and leave `supabase-db` running. Run `kubectl -n <namespace> scale deployment supabase supabase-auth supabase-rest supabase-realtime supabase-storage supabase-meta supabase-studio --replicas=0`. You can also set **Replicas** to 0 for each of these services under **Settings** → **Replicas and resources**. Wait for all listed services to stop.
3. Save the custom settings separately. Do not copy the live PostgreSQL data directory. This PostgreSQL Deployment has no database **Backups** tab. Use the port forward above to run `pg_dump 'postgres://postgres@127.0.0.1:5432/postgres' --format=custom --file=supabase.dump`. Save the dump outside the cluster. Save any other databases and roles separately.
4. Click **Back up now** for each disk. Review and apply the changes. Wait for both disks to show **Succeeded**.
5. When everything is backed up, set **Replicas** back to 1 for each service.

On a new instance, prepare matching roles and extensions and restore into an empty database before starting the other services.

To restore in the same project, restore the database with `pg_restore`, then restore both disks under **Backups**. A new installation in another project doesn't list these disk backups. To restore the disks there, you need the secrets `supabase-storage-backup` and `supabase-studio-backup` from the old project. They hold the S3 keys and the backup passwords, so save a copy before you delete that project. Then follow the [K8up restore guide](https://docs.k8up.io/k8up/2.16/how-tos/restore.html). See [Backup and restore](https://supabase.com/docs/guides/self-hosting/docker#backups) in the Supabase docs.

After restoring, sign in and check a table row, an upload and a saved snippet.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

### Data, deletion and rollback

Your data lives on three volumes, `supabase-db` for the database, `supabase-storage` for uploaded files and `supabase-studio` for SQL snippets saved in Studio. Deleting the template deletes these volumes and everything on them, so back up first. Rolling back an image does not undo the database migrations a newer version ran. To go back to an older version, restore a backup taken before the update.

## Troubleshooting

### Studio or the API shows 502 or does not load

Open the service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. Start with `supabase-db`. The other services wait for it and restart until it is ready. If **Events** on the **Deployments** tab show `OOMKilled`, raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### The API answers 401 Invalid JWT

The key your app sends was signed with another `jwt-secret`. This happens after you change it or install again. Get the current `anon` key as Getting started shows. If you changed `jwt-secret`, check that you restarted every service named in Change the JWT secret.

### The Logs pages in Studio are empty

The template leaves out the Logflare analytics service, so Studio has no logs to show. Read each service's logs on its **Logs** tab in Zeabur OSS.
