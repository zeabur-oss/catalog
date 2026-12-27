## Introduction

[CLIProxyAPI](https://github.com/router-for-me/CLIProxyAPI) is an API proxy. Clients send OpenAI-style or Gemini-style requests to it, and it forwards them to the model providers you set up.

This template runs one CLIProxyAPI instance behind your domain. The API is protected by a key that is generated at deploy time. There is no web page and no sign-in. The management API is not on the domain.

## Getting started

If you set **Secret name**, replace `app-secrets` with that name throughout this guide, including in the commands.

1. In Zeabur OSS, open the `cliproxyapi` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**, for example `cliproxyapi.example.com`.
2. Get the API key. Open **Variables** and click the eye icon next to `API_KEY`. Without Zeabur OSS, read Secret `app-secrets`, key `api-key`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.api-key}' | base64 -d
   ```

3. Point your client at `https://cliproxyapi.example.com/v1` (or `/v1beta` for Gemini-style clients) and send the key as a Bearer token. Calls without it get `401`.
4. Get the management key when you need it. It is the key `management-key` in the same `app-secrets` list, or with kubectl:

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.management-key}' | base64 -d
   ```

The API key only lets clients in. Credentials for the model providers are separate; see Configuration.

## Configuration

### Call the management API

The management API only accepts calls from inside the pod. Zeabur OSS has no screen for this, so open a tunnel with `kubectl`, then send the management key as a Bearer token:

```sh
kubectl -n <namespace> port-forward deployment/cliproxyapi 8317:8317 --address 127.0.0.1
curl -H 'Authorization: Bearer <management key>' http://localhost:8317/v8/management/config
```

See [Management API v8](https://help.router-for.me/management/apiv8.html).

### Add a provider credential

Upload a credential file that the CLIProxyAPI login command created. With the tunnel from the previous item open:

```sh
curl -X POST -H 'Authorization: Bearer <management key>' \
  -F file=@<credential>.json \
  http://localhost:8317/v8/management/credentials
```

The file is stored on the volume and survives restarts. See [Management API v8](https://help.router-for.me/management/apiv8.html) and [Authentication Directory](https://help.router-for.me/configuration/auth-dir.html).

Provider keys that you write through `/config` are kept only until the pod restarts, because the template builds the configuration file again on every start.

### Back up and restore

- Volume `cliproxyapi-data` at `/data` — Provider credentials in `/data/auth`.
- Secret selected by `secretName` (default `app-secrets`) — Clients use `api-key`. The management interface needs `management-key`.

Save changes made through `/config` separately before restarting. They do not persist.

Use an existing client key to list models on the restored service.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The management API returns 401 or stops answering

Five wrong keys in a row from one address ban that address for about 30 minutes. Check that you use the value of `management-key`, not `api-key`, and wait for the ban to end. See [Management API v8](https://help.router-for.me/management/apiv8.html).

### The page shows 502 or does not load

Open the `cliproxyapi` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs deployment/cliproxyapi` and the events with `kubectl -n <namespace> get events --sort-by=.lastTimestamp`.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### Requests fail with a model provider error

The `api-key` only lets your client in. The provider needs its own credential, as in Add a provider credential. When a request fails, read the **Logs** tab of the `cliproxyapi` service, then check three things. The model name in the request must be one that a credential you added can use. That credential must still be valid. And its account must not be over its rate limit or quota at the provider. See [Authentication Directory](https://help.router-for.me/configuration/auth-dir.html) in the CLIProxyAPI docs.
