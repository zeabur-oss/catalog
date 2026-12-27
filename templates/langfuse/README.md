## Introduction

[Langfuse](https://langfuse.com/) records what your LLM app does. For each request you see the prompt, the answer, the tokens, the cost and the time, and you can manage prompts and score answers.

This template runs the web app, a worker, PostgreSQL, ClickHouse for the traces, a Dragonfly queue and SeaweedFS for files. Your account, a project and its API keys exist after the install.

The services reserve 2.3 GiB of memory together. They use about 1.3 GiB without traffic, and more with many traces or large queries. Use a server with at least 4 GiB of memory.

## Getting started

1. In Zeabur OSS, open the `langfuse` service. When **Overview** shows its replica as ready, Langfuse is up. The first start creates the tables, which takes one to three minutes. Its domain is on the **Networking** tab under **Public domains**, for example `langfuse.example.com`.
2. Get your password. Open **Variables** and click the eye icon next to `LANGFUSE_INIT_USER_PASSWORD`. Without Zeabur OSS, read Secret `langfuse-secrets`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret langfuse-secrets -o jsonpath='{.data.password}' | base64 -d
   ```
3. Open the domain and sign in with the email from the install form and this password. The project **My project** is ready.
4. Get the API keys of the project. This command prints them as variables for your app. An app in the same Zeabur project uses `http://langfuse:3000` as the address, and an app elsewhere uses your domain:

   ```sh
   key() { kubectl -n <namespace> get secret langfuse-secrets -o jsonpath="{.data.$1}" | base64 -d; }
   echo "LANGFUSE_PUBLIC_KEY=pk-lf-$(key public-key)"
   echo "LANGFUSE_SECRET_KEY=sk-lf-$(key secret-key)"
   echo "LANGFUSE_BASE_URL=https://langfuse.example.com"
   ```

   Without kubectl, open **Settings** → **API Keys** in the Langfuse project and create a new pair.

   The template generated the other passwords too. They are in `langfuse-secrets`, and the password of the queue is in `langfuse-queue`. You do not need them to use Langfuse.
5. Send a first trace. Set the three variables, run `pip install langfuse`, and run this program:

   ```python
   from langfuse import get_client

   langfuse = get_client()
   with langfuse.start_as_current_observation(as_type="generation", name="hello", model="gpt-5") as generation:
       generation.update(input="Hello?", output="Hi there!", usage_details={"input": 5, "output": 3})
   langfuse.flush()
   ```

   The trace is under **Tracing** after a few seconds.

See [the integrations](https://langfuse.com/integrations) for the OpenAI SDK, LangChain, LiteLLM and others.

## Configuration

### Add a person

Visitors cannot sign up. To let a colleague in:

1. In Langfuse, open **Settings** → **Members** of the organization, click **Add new member** and enter the email.
2. In Zeabur OSS, open the **Variables** tab of `langfuse` and set `AUTH_DISABLE_SIGNUP` to `false`. When the service is ready again, the person opens `https://<your domain>/auth/sign-up` and signs up with this email.
3. Set `AUTH_DISABLE_SIGNUP` back to `true`.

### Send email

Langfuse needs a mail server to change a password and to send invitations. Set these variables on both `langfuse` and `langfuse-worker`:

```dotenv
SMTP_CONNECTION_URL=smtp://user:password@smtp.example.com:587
EMAIL_FROM_ADDRESS=langfuse@example.com
```

### Change the domain

Files are uploaded to and downloaded from the path `/langfuse-files` of the domain. After you change the domain, set the variable `DOMAIN` on both `langfuse` and `langfuse-worker`, and keep this path on the new domain.

### Enterprise features

Langfuse is MIT licensed, except for its `ee` directories, which have [a license of their own](https://github.com/langfuse/langfuse/blob/main/ee/LICENSE). Features such as audit logs need a license key. See [Enterprise license key](https://langfuse.com/self-hosting/license-key) in the Langfuse docs.

### Back up and restore

- `langfuse-db` — Accounts, projects and prompts.
- Volume `langfuse-clickhouse-data` at `/var/lib/clickhouse` — Trace data.
- Volume `langfuse-s3-data` at `/data` — Both buckets below.
- `langfuse-events` — Events in `LANGFUSE_S3_EVENT_UPLOAD_BUCKET`.
- `langfuse-files` — Media and batch exports in `LANGFUSE_S3_MEDIA_UPLOAD_BUCKET` and `LANGFUSE_S3_BATCH_EXPORT_BUCKET`.
- Secret `langfuse-secrets` — `encryption-key` decrypts provider keys. Existing API keys depend on `salt`.
- Secret `langfuse-queue` — Workers need `password` to reach the queue.

1. Pause ingestion and stop `langfuse`.
2. Wait for `langfuse-worker` to empty `langfuse-dragonfly`. Skip the empty queue.
3. Stop `langfuse-worker`.
4. Stop `langfuse-clickhouse` and `langfuse-s3` before backing up their disks.
5. Restore both stores before restarting the worker.

Find a saved trace in its project and open its media.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### Langfuse does not become ready

Open the `langfuse` service in Zeabur OSS and read the **Logs** tab. It waits for the database, ClickHouse, the queue and the file storage before it starts, so also check that these services are ready. If a replica stays pending, open **Deployments** and switch to **Events**. `Insufficient memory` means that the server has less than 2.3 GiB left. If Events show `OOMKilled`, raise **Maximum memory** under **Settings** → **Compute**.

Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs deployment/langfuse --all-containers`.

### Traces do not show up

Check the keys and the address first. `401` in the log of your app means that a key is wrong. Then read the **Logs** tab of `langfuse-worker`, which writes the traces to ClickHouse. A short program must call `langfuse.flush()` before it ends.
