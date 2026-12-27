## Introduction

[LibreChat](https://github.com/danny-avila/LibreChat) is a chat app for AI models. People sign in, talk to models, and search their conversations.

This template runs LibreChat behind your domain, with MongoDB for data, Meilisearch for search, and PostgreSQL with pgvector for document search. Chat and document embeddings use the OpenAI API key you chose in the install form.

## Getting started

If you set **Secret name**, replace `app-secrets` with that name throughout this guide, including in the commands.

1. In Zeabur OSS, open the `librechat` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**, for example `chat.example.com`.
2. The template creates the administrator account at deploy time, from the administrator email you entered in the install form. Get its password. Open **Variables** and click the eye icon next to `BOOTSTRAP_PASSWORD`. Without Zeabur OSS, read Secret `app-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Sign in with the administrator email and that password. Public registration is off, so nobody else can sign up. Changing the Secret later does not reset the password of an existing account.

The other keys in `app-secrets` (`mongo-password`, `jwt-secret`, `jwt-refresh-secret`, `creds-key`, `creds-iv` and `meili-key`) are for LibreChat's own services. Keep them for the life of the data.

## Configuration

### Change the OpenAI API key

The key is in the Secret you chose in the install form, key `OPENAI_API_KEY`. On the `librechat` service, open **Variables**, click **Edit**, then **Edit in the secret** below `OPENAI_API_KEY`. Enter a new value for `OPENAI_API_KEY`, then click **Add to changes** and **Save**. In the window that opens, click **Restart them too** and apply the changes. This restarts `librechat` and `rag-api`, which both read the key.

See [OpenAI](https://www.librechat.ai/docs/configuration/pre_configured_ai/openai).

### Back up and restore

- `mongodb` — Users and chats. Retain the original MongoDB user Secrets for restore.
- `rag-db` — Document embeddings.
- Volume `librechat-data` at `/app/data`, `/app/uploads`, `/app/client/public/images`, `/app/skill` — App data, uploads, images and skills.
- Volume `data-meilisearch-0` at `/meili_data` — Search index.
- Secret selected by `secretName` (default `app-secrets`) — `creds-key` and `creds-iv` decrypt saved credentials. Search needs `meili-key`.
- Secret selected by `providerSecret` — Model calls need `OPENAI_API_KEY`.

Stop LibreChat during the backup so the files and databases match:

1. On `librechat` and `meilisearch`, open **Settings** → **Backups**. Click **Back up this disk** for each disk. You do this once, and it needs K8up. See [Set up disk backups](https://oss.zeabur.com/docs/zeabur/configure/volumes/#set-up-disk-backups).
2. Run `kubectl -n <namespace> scale deployment librechat rag-api --replicas=0`. You can also set **Replicas** to 0 for each of these services under **Settings** → **Replicas and resources**. Wait for all listed services to stop.
3. Save a Meilisearch dump outside the cluster.
4. Run `kubectl -n <namespace> scale statefulset/meilisearch --replicas=0` and wait for Meilisearch to stop before backing up its disk so the index cannot change mid-copy.
5. Open `mongodb` and `rag-db` in turn. Click **More** → **Export** for each database.
6. Click **Back up now** for each disk. Review and apply the changes. Wait for both disks to show **Succeeded**.
7. When everything is backed up, set **Replicas** back to 1 for each service.

Scheduled backups of the databases and disks run at different times, so they may not match. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.

After restoring, search an old chat and retrieve a document with a saved credential.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `librechat` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the service is slow or keeps reconnecting, open the **Usage** tab. **Near memory max** means the memory is close to the limit. Raise **Maximum memory** the same way. If chats work but file search fails, check the `rag-api` service the same way. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs deployment/librechat` and the events with `kubectl -n <namespace> get events --sort-by=.lastTimestamp`.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### A chat or a file search fails with a model provider error

Chat and document embeddings use the key `OPENAI_API_KEY` from the Secret you chose in the install form. When a request fails, read the **Logs** tab of the `librechat` service. For a file search, read the `rag-api` service as well. Then check three things. The key must be valid. The model you picked must be available to that key. And your account must not be over its rate limit or quota at OpenAI. See [OpenAI](https://www.librechat.ai/docs/configuration/pre_configured_ai/openai) in the LibreChat docs.
