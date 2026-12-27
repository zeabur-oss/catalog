## Introduction

[Paperless-ngx](https://docs.paperless-ngx.com/) is a document archive. You upload scans and files, it reads their text with OCR, and you find them again with search, tags and correspondents.

This template runs one Paperless-ngx behind your domain, with its own PostgreSQL database and a Dragonfly queue. Documents are on a 20 GiB volume. Sign-up is off, and an administrator account named `admin` is created at the first start.

## Getting started

1. In Zeabur OSS, open the `paperless-ngx` service. When **Overview** shows its replica as ready, the service is up. The first start takes a few minutes. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `paperless.example.com`.
2. Sign in as `admin`. Get the password from the `paperless-ngx` service: open **Variables** and click the eye icon next to `PAPERLESS_ADMIN_PASSWORD`. Without Zeabur OSS, read Secret `paperless-ngx-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret paperless-ngx-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Change the password in Paperless-ngx after you sign in. Paperless-ngx does not change the password of an account that exists, so a later change to the Secret does not change it.
4. Upload your first document with the upload button.

The same Secret holds `secret-key`, which signs sessions, and `redis-password`, the password of the queue. You do not need them to sign in.

## Configuration

### Set the OCR language

The `ocrLanguage` input sets the language Paperless-ngx expects in your documents, as Tesseract codes such as `eng` or `deu+eng`. The image includes English, German, Italian, Spanish and French. Other languages need an extra install at start, which the template does not do. See [`PAPERLESS_OCR_LANGUAGE`](https://docs.paperless-ngx.com/configuration/#PAPERLESS_OCR_LANGUAGE) in the Paperless-ngx docs.

### Create an API token

Open your user menu, then **My Profile**, and create an API auth token. Send it in the `Authorization` header:

```sh
curl -H "Authorization: Token <token>" https://paperless.example.com/api/documents/
```

See [The REST API](https://docs.paperless-ngx.com/api/) in the Paperless-ngx docs.

### Back up the data

Paperless-ngx keeps its records in the `paperless-ngx-db` database. The original and archived documents are on the volume `paperless-ngx-media`, mounted at `/usr/src/paperless/media`. The search index and the classification model are on the volume `paperless-ngx-data`.

Stop Paperless-ngx during the backup so the files and database match:

1. On `paperless-ngx`, open **Settings** → **Backups**. Click **Back up this disk** for each disk. You do this once, and it needs K8up. See [Set up disk backups](https://oss.zeabur.com/docs/zeabur/configure/volumes/#set-up-disk-backups).
2. Under **Settings** → **Replicas and resources**, set **Replicas** to 0 for the service, or run `kubectl -n <namespace> scale deployment/paperless-ngx --replicas=0`. Wait for the service to stop.
3. Open `paperless-ngx-db` and click **More** → **Export**.
4. Click **Back up now** for each disk. Review and apply the changes. Wait for both disks to show **Succeeded**.
5. When everything is backed up, set **Replicas** back to 1.

The temporary folders `consume` and `export` are empty after a restart. Do not leave files there. Scheduled backups of the database and the disks run at different times, so they may not match. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.

## Troubleshooting

### The page shows 502 or does not load

Open the `paperless-ngx` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### The page shows Bad Request (400)

Paperless-ngx accepts only the host name in the domain you entered in the install form. Open the site with that domain, not with an IP address or another name.
