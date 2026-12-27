## Introduction

[Hermes Agent](https://github.com/NousResearch/hermes-agent) is an AI agent that works through an API and a web dashboard. The API follows the OpenAI format, so OpenAI-compatible clients can use the agent as a backend.

This template runs Hermes Agent with two domains: one for the API and one for the dashboard. The agent calls the model through OpenRouter or the OpenAI-compatible endpoint you entered in the install form.

## Getting started

1. In Zeabur OSS, open the `hermes-agent` service. When **Overview** shows its replica as ready, the service is up. Both domains are on the **Networking** tab under **Public domains**, for example `hermes.example.com` for the API and `hermes-admin.example.com` for the dashboard.
2. Get the dashboard password. Open **Variables** and click the eye icon next to `HERMES_DASHBOARD_BASIC_AUTH_PASSWORD`. Without Zeabur OSS, read Secret `hermes-secrets`, key `dashboard-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret hermes-secrets -o jsonpath='{.data.dashboard-password}' | base64 -d
   ```

3. Open the dashboard domain and sign in as `admin` with that password.
4. Get the API key. On **Variables**, click the eye icon next to `API_SERVER_KEY`. With kubectl:

   ```sh
   kubectl -n <namespace> get secret hermes-secrets -o jsonpath='{.data.api-key}' | base64 -d
   ```

5. Call the API at `https://hermes.example.com/v1` and send the key as a Bearer token:

   ```sh
   curl https://hermes.example.com/v1/chat/completions \
     -H "Authorization: Bearer <api key>" \
     -H "Content-Type: application/json" \
     -d '{"model": "hermes-agent", "messages": [{"role": "user", "content": "Hello!"}]}'
   ```

The key of your model provider is not in `hermes-secrets`. It is in the Secret you chose in the install form, key `api-key`. The key `dashboard-session-key` in `hermes-secrets` signs dashboard sessions.

## Configuration

### Connect a client

Open WebUI, LobeChat, LibreChat and other OpenAI-compatible clients can use the agent. Set the API base URL to `https://hermes.example.com/v1` and the API key to the value of `api-key` in `hermes-secrets`. See [API Server](https://hermes-agent.nousresearch.com/docs/user-guide/features/api-server).

### Change the provider API key

On the service's **Variables** tab, click **Edit**, then **Edit in the secret** below `LLM_API_KEY`. Enter a new value for `api-key`, then click **Add to changes** and **Save**. In the window that opens, click **Restart it too** and apply the changes.

The template writes the model, endpoint and key from the install form into the Hermes configuration on every start. A change of the model in the dashboard lasts only until the next restart.

See [Web Dashboard](https://hermes-agent.nousresearch.com/docs/user-guide/features/web-dashboard) for what the dashboard manages.

### Back up and restore

- Volume `hermes-data` at `/opt/data` — Profiles, `.env` and `config.yaml`.
- Secret `hermes-secrets` — Clients need `api-key`. Changing `dashboard-session-key` ends dashboard sessions.
- Secret selected by `providerSecret` — Model calls need `api-key`.

Stop the gateway first.

Check a saved profile and its messaging allowlist before reconnecting the gateway.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `hermes-agent` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs deployment/hermes-agent` and the events with `kubectl -n <namespace> get events --sort-by=.lastTimestamp`.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### Requests fail with a model provider error

Hermes calls the model with the model name, endpoint and key from the install form. When a call fails, read the **Logs** tab of the `hermes-agent` service, then check three things. The model name must exist at your provider. The key `api-key` in the Secret you chose in the install form must be valid. And your account must not be over its rate limit or quota at the provider. See [AI Providers](https://hermes-agent.nousresearch.com/docs/integrations/providers) in the Hermes docs.
