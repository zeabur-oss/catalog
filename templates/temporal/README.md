## Introduction

[Temporal](https://temporal.io/) runs background work as workflows: code that calls other services, waits and retries. Temporal records each step, so a workflow continues where it stopped when a server or an app restarts. Your code runs in your own app, called a worker, with an SDK for Go, Java, Python, TypeScript, .NET, PHP or Ruby.

This template runs the Temporal server, its web UI and a PostgreSQL database. The namespace `default` is ready after the install. The server uses about 250 MiB of memory without workflows, and the web UI about 20 MiB.

Temporal has no sign-in in this template. Only apps in the same project can reach it, so install it in the project of the apps that use it.

## Getting started

1. In Zeabur OSS, open the `temporal-ui` service. When **Overview** shows its replica as ready, the server and the namespace are ready too. This takes about one minute.
2. The web UI has no public domain. Open it through kubectl on your computer, and leave the command running. If kubectl is not connected to the cluster yet, see [Sign in with kubectl](https://oss.zeabur.com/docs/zeabur/deploy/from-outside/#sign-in-with-kubectl).

   ```sh
   kubectl -n <namespace> port-forward service/temporal-ui 8080:8080
   ```

   Then open `http://localhost:8080`.
3. Run a first workflow from your computer. In a second terminal, forward the server:

   ```sh
   kubectl -n <namespace> port-forward service/temporal 7233:7233
   ```
4. Save this file as `hello.py`:

   ```python
   import asyncio, os
   from datetime import timedelta
   from temporalio import activity, workflow
   from temporalio.client import Client
   from temporalio.worker import Worker

   @activity.defn
   async def greet(name: str) -> str:
       return f"Hello, {name}!"

   @workflow.defn
   class Greeting:
       @workflow.run
       async def run(self, name: str) -> str:
           return await workflow.execute_activity(greet, name, start_to_close_timeout=timedelta(seconds=10))

   async def main():
       client = await Client.connect(os.environ["TEMPORAL_ADDRESS"], namespace=os.environ["TEMPORAL_NAMESPACE"])
       async with Worker(client, task_queue="hello", workflows=[Greeting], activities=[greet]):
           print(await client.execute_workflow(Greeting.run, "Zeabur", id="hello-1", task_queue="hello"))

   if __name__ == "__main__":
       asyncio.run(main())
   ```
5. In a third terminal, run it. It prints `Hello, Zeabur!`, and the web UI lists the workflow `hello-1` as **Completed**.

   ```sh
   pip install temporalio
   TEMPORAL_ADDRESS=localhost:7233 TEMPORAL_NAMESPACE=default python hello.py
   ```
6. For an app in the same project, set these variables on its **Variables** tab:

   ```dotenv
   TEMPORAL_ADDRESS=temporal:7233
   TEMPORAL_NAMESPACE=default
   ```

See [the SDK guides](https://docs.temporal.io/develop) for the other languages.

## Configuration

### How long finished workflows stay

The namespace `default` keeps a finished workflow for 3 days. To change this, forward the server as in step 3 and use the [Temporal CLI](https://docs.temporal.io/cli) on your computer:

```sh
temporal operator namespace update -n default --retention 30d
```

### Add a namespace

Use a namespace for each environment or team. With the same port-forward:

```sh
temporal operator namespace create -n staging --retention 72h
```

### Change server limits

Open the `temporal` service, then **Files**, and edit `dynamic.yaml`. The server reads the file again every minute. See [Dynamic configuration](https://docs.temporal.io/references/dynamic-configuration) in the Temporal docs. `NUM_HISTORY_SHARDS` is fixed at the first start. Do not change it.

### Upgrade

An init container updates the database schema before the new server starts. Temporal supports upgrades of one minor version at a time, for example from 1.33 to 1.34, so do not skip a template version that changes the minor version. See [Upgrade the Temporal server](https://docs.temporal.io/self-hosted-guide/upgrade-server) in the Temporal docs.

### Back up and restore

- `temporal-db` — Use one S3 backup for `temporal` (workflows and history) and `temporal_visibility` (search data). A single database dump misses the other database.

Pause clients and workers before stopping `temporal-ui` and `temporal`.

Look up a workflow ID and compare its event history before restarting workers.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The web UI does not become ready

It waits for the server. Open the `temporal` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica does not start, open **Deployments** and switch to **Events**. Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs deployment/temporal --all-containers`.

### An app cannot connect

Check that the app is in the same project and uses `temporal:7233`, without `http://`. The network policies refuse apps in other projects.

### A workflow stays in Running

A workflow only moves on while a worker listens on its task queue. Open the workflow in the web UI and check that the task queue has a worker, and that the name is the same in the worker and in the code that starts the workflow.
