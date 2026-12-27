## Introduction

[Dify](https://github.com/langgenius/dify) is a platform for building LLM apps. You design workflows, agents and chat apps in a web editor, and publish them as web apps or APIs.

This template runs Dify behind your domain, with its API, worker, plugin daemon, code sandbox, PostgreSQL and a queue. Dify keeps documents and uploaded files in the S3-compatible storage you entered in the install form.

## Getting started

1. In Zeabur OSS, open the `dify` service. When **Overview** shows its replicas as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**, for example `dify.example.com`. Dify also needs its other services, such as `dify-api`, to be ready.
2. Get the initialization password. Open the `dify-api` service, open **Variables** and click the eye icon next to `INIT_PASSWORD`. Without Zeabur OSS, read Secret `dify-secrets`, key `init-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret dify-secrets -o jsonpath='{.data.init-password}' | base64 -d
   ```

3. Open `https://dify.example.com/install`. Dify asks for the initialization password first, so nobody else can claim the instance. Enter it, then create the administrator account.
4. Sign in at `https://dify.example.com` with the account you created.

The other keys in `dify-secrets` (`app-key`, `redis-password` and `sandbox-key`) are for Dify's own services. Do not share them.

## Configuration

### Add a model provider

Dify has no models until you connect a provider. In Dify, open Integrations > Model Provider, install the provider you use, click Add API Key, and enter your key. Dify checks the key before it makes the provider available. See [Model Providers](https://docs.dify.ai/en/use-dify/workspace/model-providers).

### Back up and restore

- `dify-db` — Use one S3 backup for `dify` and `dify_plugin`. These hold accounts, apps, settings and plugin records.
- `storageBucket` — The `S3_BUCKET_NAME` bucket holds documents, uploads and model encryption keys.
- Volume `dify-api-storage` at `/app/api/storage` — Local API files.
- Volume `dify-plugin-storage` at `/app/storage` — Installed plugins.
- Secret `dify-secrets` — `app-key` decrypts OAuth credentials and signs tokens and file URLs.
- Secret selected by `storageSecret` — `access-key` and `secret-key` grant bucket access. A private CA also needs `ca.crt` from `storageCASecret`.

Stop Dify during the backup so the files and databases match:

1. Open `dify-db` and set up S3 backups under **Backups**. The database may restart. On `dify-api` and `dify-plugin`, open **Settings** → **Backups**. Click **Back up this disk** for each disk. You do this once, and it needs K8up. See [Set up disk backups](https://oss.zeabur.com/docs/zeabur/configure/volumes/#set-up-disk-backups).
2. Run `kubectl -n <namespace> scale deployment dify-beat dify-api --replicas=0`. You can also set **Replicas** to 0 for both services under **Settings** → **Replicas and resources**. Wait for all listed services to stop.
3. Wait for `dify-worker` to empty `dify-dragonfly`. There is no need to back up the empty queue.
4. Then set **Replicas** to 0 for `dify-worker` and `dify-plugin`, or run `kubectl -n <namespace> scale deployment dify-worker dify-plugin --replicas=0`. Wait for both services to stop.
5. On `dify-db`, click **Backups** → **Back up now** and apply the change. This covers both databases. Copy the S3 bucket with the uploads too. Wait for the database backup to finish.
6. Click **Back up now** for each disk. Review and apply the changes. Wait for both disks to show **Succeeded**.
7. After the backups finish, set **Replicas** back to 1 for `dify-plugin` and `dify-worker` with an empty queue, then for `dify-api` and `dify-beat`.

Scheduled backups of the databases and disks run at different times, so they may not match. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) in the Zeabur OSS docs and [SECRET_KEY](https://docs.dify.ai/en/self-host/configuration/environments) in the Dify docs.

On restore, point Dify at a separate private bucket and start the services in the same order with an empty queue.

After restoring, open an existing app and check a document, a plugin and the task history for missed or repeated jobs.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `dify` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the service is slow or keeps reconnecting, open the **Usage** tab. **Near memory max** means the memory is close to the limit. Raise **Maximum memory** the same way. Dify forwards requests to `dify-api` and `dify-web`, so check these two services and `dify-worker` the same way. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs deployment/dify` and the events with `kubectl -n <namespace> get events --sort-by=.lastTimestamp`.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
