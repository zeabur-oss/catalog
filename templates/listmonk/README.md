## Introduction

[Listmonk](https://listmonk.app/) is a newsletter and mailing list manager. You write campaigns, send them to lists of subscribers and track opens and clicks. Listmonk is released under the AGPL-3.0 license.

This template runs one Listmonk behind your domain, with its own PostgreSQL database. Uploaded images and files are on a 5 GiB volume. An administrator account named `admin` is created when the database is set up.

## Getting started

1. In Zeabur OSS, open the `listmonk` service. When **Overview** shows its replica as ready, the service is up. The first start takes a few minutes, because the database is set up first. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `news.example.com`.
2. Open `https://<your domain>/admin` and sign in as `admin`. Get the password from the `listmonk` service: open **Variables** and click the eye icon next to `LISTMONK_ADMIN_PASSWORD`. Without Zeabur OSS, read Secret `listmonk-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret listmonk-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Change the password in Listmonk after you sign in. The template creates the account only once, so a later change to the Secret does not change the password.
4. Open **Settings** → **General** and set **Root URL** to `https://<your domain>`. Listmonk puts this address in the links of its emails and subscription pages.

## Configuration

### Set up email

Listmonk has no mail server by default, so campaigns are not delivered until you add one. Open **Settings** → **SMTP**, enter the host and the login of your mail provider, and send a test email. See [Mail servers](https://listmonk.app/docs/configuration/#smtp) in the Listmonk docs.

### Back up and restore

- `listmonk-db` — Subscribers, lists and campaigns.
- Volume `listmonk-uploads` at `/listmonk/uploads` — Images and other uploads.
- Secret `listmonk-secrets` — `admin-password` is for initial setup. Keep the current administrator password separately if you changed it.

Stop Listmonk during the backup so the files and database match:

1. Pause campaigns before backing up. Keep delivery off on the copy.
2. On `listmonk`, open **Settings** → **Backups**. Click **Back up this disk**. You do this once, and it needs K8up. See [Set up disk backups](https://oss.zeabur.com/docs/zeabur/configure/volumes/#set-up-disk-backups).
3. Under **Settings** → **Replicas and resources**, set **Replicas** to 0 for the service, or run `kubectl -n <namespace> scale deployment/listmonk --replicas=0`. Wait for the service to stop.
4. Open `listmonk-db` and click **More** → **Export**.
5. Click **Back up now** for the disk. Review and apply the changes. Wait for the disk to show **Succeeded**.
6. When everything is backed up, set **Replicas** back to 1.

Scheduled backups of the database and the disk run at different times, so they may not match. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.

After restoring, check an existing list and preview a campaign with an image.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `listmonk` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
