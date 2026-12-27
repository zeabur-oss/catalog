## Introduction

[AnythingLLM](https://anythingllm.com/) is an app to chat with your documents and run AI agents. You choose the model provider and the vector database. Without changes, it stores vectors in its built-in LanceDB.

This template runs one AnythingLLM behind your domain. It keeps its data, which is SQLite, LanceDB and your uploads, on a 10 GiB volume. The web interface asks for a generated password from the first start.

## Getting started

1. In Zeabur OSS, open the `anythingllm` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `anythingllm.example.com`.
2. Get the password. On the `anythingllm` service, open **Variables** and click the eye icon next to `AUTH_TOKEN`. Without Zeabur OSS, read Secret `anythingllm-secrets`, key `auth-token`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret anythingllm-secrets -o jsonpath='{.data.auth-token}' | base64 -d
   ```

3. Open the domain and sign in with that password. Then choose your model provider in the AnythingLLM settings.

## Configuration

### Change the password

AnythingLLM reads the password from the Secret at every start. To change it, edit `auth-token` in `anythingllm-secrets` and click **Restart** at the top of the `anythingllm` service page. When you turn on multi-user mode in AnythingLLM, accounts replace this password.

### Keep the encryption keys

AnythingLLM encrypts the keys and settings it stores with `sig-key` and `sig-salt` in `anythingllm-secrets`. Keep a copy. If the Secret is lost, AnythingLLM cannot read those values again, and you enter them again.

### Back up and restore

- Volume `anythingllm-data` at `/app/server/storage` — SQLite, LanceDB, uploads and the `.env` settings file.
- Secret `anythingllm-secrets` — Without `sig-key` and `sig-salt`, saved settings and API keys cannot be decrypted.

Stop `anythingllm` for a full backup. A live copy can mix different versions of SQLite and the index.

For an extra copy of `/app/server/storage`, use **Files** on `anythingllm` while it is running. For a large folder, use kubectl instead.

```sh
kubectl -n <namespace> get pods
kubectl -n <namespace> cp <replica>:/app/server/storage ./anythingllm-data
```

Open an existing workspace and check its provider settings.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `anythingllm` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### The service takes a while to start

At every start, AnythingLLM prepares its database before the web interface answers. Wait until **Overview** shows the replica as ready.
