## Introduction

[n8n](https://github.com/n8n-io/n8n) is a workflow automation tool. You connect apps and services with nodes, and n8n runs the workflows on a trigger or a schedule.

This template runs n8n in queue mode behind your domain, with its own PostgreSQL database and a Dragonfly queue. The `n8n` service serves the editor and receives webhooks and triggers, and puts each production execution on the queue. The `n8n-worker` service takes executions from the queue and runs them. Code nodes run in task runners: a separate `task-runner` Pod for the `n8n` service, and a `task-runner` container in each worker Pod. The owner account is created at the start, so there is no setup screen.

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

4. Secret `n8n-secrets` also holds `runner-token`, the shared secret that n8n and the task runner use to trust each other. It also holds `redis-password`, the password of the `n8n-dragonfly` queue. You need neither for daily use. On **Variables**, they are `N8N_RUNNERS_AUTH_TOKEN` and `QUEUE_BULL_REDIS_PASSWORD`. Without Zeabur OSS, use kubectl:

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.runner-token}' | base64 -d
   ```

## Configuration

### Change the owner password

n8n sets the owner account from the install form and the Secret at every start, and shows the owner details as read-only in its interface. To change the password, open **Variables** on the `n8n` service, click **Edit**, then **Edit in the secret** below `OWNER_PASSWORD`. Enter a new value for `owner-password`, then click **Add to changes** and **Save**. In the window that opens, click **Restart them too** and apply the changes.

See [Change the instance owner email](https://docs.n8n.io/deploy/host-n8n/configure-n8n/change-instance-owner-email) in the n8n docs.

### Call a workflow with a webhook

The Webhook node has two URLs. The test URL works while you select Listen for Test Event, and shows the incoming data in the editor. The production URL works after you publish the workflow. Both start with your domain. See [Webhook node](https://docs.n8n.io/integrations/builtin/core-nodes/n8n-nodes-base.webhook/) in the n8n docs.

### Add workers

Each worker runs up to 10 executions at a time. To run more, raise the replicas of the `n8n-worker` service. In Zeabur OSS, change them under **Settings**. Every worker connects to the database, so watch the database's connections and memory when you add many. See [Queue mode](https://docs.n8n.io/hosting/scaling/queue-mode/) in the n8n docs.

Executions that you start in the editor run on the `n8n` service, so you see them as they run. Executions from triggers, schedules and production webhooks run on the workers.

### Back up or move the data

n8n keeps workflows, credentials and execution history in the `n8n-db` database. In queue mode, n8n also keeps the files that workflows save, such as binary data, in the database. A backup needs the database, the encryption key and, to move to another n8n, an export of your workflows and credentials. The `n8n-dragonfly` queue saves a snapshot on its own volume every five minutes and when it stops, so executions that wait in the queue survive a restart.

1. Back up the database. In the project, open the `n8n-db` database. Under **Backups**, set up S3 backups. To get a file instead, click **More** → **Export**. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.
2. Keep the encryption key from Getting started. Without it, n8n cannot read the saved credentials.
3. Export the workflows and credentials. Click **Terminal** at the top of the `n8n` service page and run:

   ```sh
   n8n export:workflow --backup --output=/home/node/.n8n/backups/workflows/
   n8n export:credentials --backup --output=/home/node/.n8n/backups/credentials/
   ```

   Then open the **Files** tab of the `n8n` service and download these two folders. Do not download the whole volume. A big folder can time out.

To move to another n8n, upload the two folders on the **Files** tab of the new `n8n` service and run the import with **Terminal**:

```sh
n8n import:workflow --separate --input=<workflows folder>
n8n import:credentials --separate --input=<credentials folder>
```

The new n8n must use the same encryption key, or it cannot read the credentials. If it cannot, add `--decrypted` to `n8n export:credentials`. That file holds the credentials in plain text, so delete it after the import. The export holds no users, execution history, variables or instance settings.

See [Back up and restore](https://docs.n8n.io/deploy/host-n8n/keep-n8n-running/backup-and-restore) and [Use the command line](https://docs.n8n.io/deploy/host-n8n/configure-n8n/use-the-command-line) in the n8n docs.

## Troubleshooting

### The page shows 502, does not load or keeps reconnecting

Open the `n8n` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. A service that is slow or keeps reconnecting is often short of memory too, so check **Events** and **Maximum memory** for it as well. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### A Code node does not run

In the editor, Code nodes run in the `task-runner` service, which connects to n8n with `runner-token`. Open the `task-runner` service in Zeabur OSS, check that **Overview** shows its replica as ready, and read the **Logs** tab. In production executions, they run in the `task-runner` container of the worker Pod. Read the **Logs** tab of the `n8n-worker` service.

See [Task runners](https://docs.n8n.io/deploy/host-n8n/configure-n8n/set-up-task-runners) in the n8n docs.

### Production executions stay queued

The workers take executions from the `n8n-dragonfly` queue. Open the `n8n-worker` service in Zeabur OSS, check that **Overview** shows its replicas as ready, and read the **Logs** tab. A worker becomes ready only when it reaches the database and the queue. If it does not reach the queue, check that the `n8n-dragonfly` Pod is running.
