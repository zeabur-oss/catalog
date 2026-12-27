## Introduction

[n8n](https://github.com/n8n-io/n8n) is a workflow automation tool. You connect apps and services with nodes, and n8n runs the workflows on a trigger or a schedule.

This template runs one n8n behind your domain, with its own PostgreSQL database. Code nodes run in a separate `task-runner` Pod. The owner account is created at the start, so there is no setup screen.

## Getting started

1. In Zeabur OSS, open the `n8n` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `n8n.example.com`.
2. Sign in with the owner email you entered in the install form. Get the password from the `n8n` service: open **Variables** and click the eye icon next to `OWNER_PASSWORD`. Without Zeabur OSS, read Secret `n8n-secrets`, key `owner-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.owner-password}' | base64 -d
   ```

3. Keep a copy of the encryption key in a safe place. n8n encrypts the credentials it saves with this key. Find it the same way: on **Variables**, click the eye icon next to `N8N_ENCRYPTION_KEY`. Without Zeabur OSS, read Secret `n8n-secrets`, key `encryption-key`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.encryption-key}' | base64 -d
   ```

4. Secret `n8n-secrets` also holds `runner-token`, the shared secret that n8n and the task runner use to trust each other. You do not need it for daily use. On **Variables**, it is `N8N_RUNNERS_AUTH_TOKEN`. Without Zeabur OSS, use kubectl:

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.runner-token}' | base64 -d
   ```

## Configuration

### Change the owner password

n8n sets the owner account from the install form and the Secret at every start, and shows the owner details as read-only in its interface. To change the password, open **Variables** on the `n8n` service, click **Edit**, then **Edit in the secret** below `OWNER_PASSWORD`. Enter a new value for `owner-password`, then click **Add to changes** and **Save**. In the window that opens, click **Restart them too** and apply the changes.

See [Change the instance owner email](https://docs.n8n.io/deploy/host-n8n/configure-n8n/change-instance-owner-email) in the n8n docs.

### Call a workflow with a webhook

The Webhook node has two URLs. The test URL works while you select Listen for Test Event, and shows the incoming data in the editor. The production URL works after you publish the workflow. Both start with your domain. See [Webhook node](https://docs.n8n.io/integrations/builtin/core-nodes/n8n-nodes-base.webhook/) in the n8n docs.

### Back up and restore

- `n8n-db` — Workflows, credentials and execution history.
- Volume `n8n-data` at `/home/node/.n8n` — Settings and workflow files, including `/home/node/.n8n/binaryData`. Neither the database nor the workflow export includes these files.
- Secret `n8n-secrets` — Without the original `encryption-key`, n8n cannot read saved credentials.

Stop n8n during the backup so the files and database match:

1. On `n8n`, open **Settings** → **Backups**. Click **Back up this disk**. You do this once, and it needs K8up. See [Set up disk backups](https://oss.zeabur.com/docs/zeabur/configure/volumes/#set-up-disk-backups).
2. Run `kubectl -n <namespace> scale deployment n8n task-runner --replicas=0`. You can also set **Replicas** to 0 for each of these services under **Settings** → **Replicas and resources**. Wait for all listed services to stop.
3. Open `n8n-db` and click **More** → **Export**.
4. Click **Back up now** for the disk. Review and apply the changes. Wait for the disk to show **Succeeded**.
5. When everything is backed up, set **Replicas** back to 1 for each service.

Scheduled backups of the database and the disk run at different times, so they may not match. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.

To recover `binaryData`, restore the `n8n-data` disk under **Backups**. See [Binary data environment variables](https://docs.n8n.io/hosting/configuration/environment-variables/binary-data/) in the n8n docs.

You need to export workflows and credentials only when you move to another n8n. Start `n8n`, then run these commands in its terminal:

```sh
n8n export:workflow --backup --output=/home/node/.n8n/backups/workflows/
n8n export:credentials --backup --output=/home/node/.n8n/backups/credentials/
```

On the **Files** tab, download both folders. Each one downloads as a `.tar` file. Extract both. On the **Files** tab of the new `n8n` service, create the two folders and upload the files into them. Then run these commands in its terminal:

```sh
n8n import:workflow --separate --input=<workflows folder>
n8n import:credentials --separate --input=<credentials folder>
```

The new n8n must use the same encryption key, or it cannot read the credentials. If it cannot, add `--decrypted` to `n8n export:credentials`. That file holds the credentials in plain text, so delete it after the import. The export holds no users, execution history, variables or instance settings.

See [Back up and restore](https://docs.n8n.io/deploy/host-n8n/keep-n8n-running/backup-and-restore) and [Use the command line](https://docs.n8n.io/deploy/host-n8n/configure-n8n/use-the-command-line) in the n8n docs.

After restoring, open a past execution and run a workflow with a saved test credential.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502, does not load or keeps reconnecting

Open the `n8n` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. A service that is slow or keeps reconnecting is often short of memory too, so check **Events** and **Maximum memory** for it as well. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### A Code node does not run

Code nodes run in the `task-runner` service, which connects to n8n with `runner-token`. Open the `task-runner` service in Zeabur OSS, check that **Overview** shows its replica as ready, and read the **Logs** tab.

See [Task runners](https://docs.n8n.io/deploy/host-n8n/configure-n8n/set-up-task-runners) in the n8n docs.
