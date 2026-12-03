## Introduction

[Paperless-ngx](https://docs.paperless-ngx.com/) is a document archive. You upload scans and files, it reads their text with OCR, and you find them again with search, tags and correspondents.

This template runs one Paperless-ngx behind your domain, with its own PostgreSQL database and a Dragonfly queue. Documents are on a 20 GiB volume. Sign-up is off, and an administrator account named `admin` is created at the first start.

## Getting started

1. In Zeabur OSS, open the `paperless-ngx` service. When **Overview** shows its replica as ready, the service is up. The first start takes a few minutes. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `paperless.example.com`.
2. Sign in as `admin`. Get the password from the `paperless-ngx` service: open **Variables**, click `paperless-ngx-secrets` under **From config files and secrets**, and click the eye icon next to `admin-password`. Without Zeabur OSS, read Secret `paperless-ngx-secrets`, key `admin-password`, with kubectl:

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

Paperless-ngx keeps its records in the `paperless-ngx-db` database. In the project, open `paperless-ngx-db`. Under **Backups**, set up S3 backups. To get a file instead, click **More** → **Export**. The original and archived documents are on the volume `paperless-ngx-media`, mounted at `/usr/src/paperless/media`. The search index and the classification model are on the volume `paperless-ngx-data`. Copy the media volume with the **Files** tab of the `paperless-ngx` service. For a large folder, use kubectl. `kubectl -n <namespace> get pods` lists the replica names:

```sh
kubectl -n <namespace> cp <replica>:/usr/src/paperless/media ./paperless-media
```

The `consume` and `export` folders are temporary and are empty after a restart. Do not leave files in them. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.

## Troubleshooting

### The page shows 502 or does not load

Open the `paperless-ngx` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### The page shows Bad Request (400)

Paperless-ngx accepts only the host name in the domain you entered in the install form. Open the site with that domain, not with an IP address or another name.
