## Introduction

[Caddy](https://caddyserver.com/) is a web server and reverse proxy.

This template runs one Caddy behind your domain. It answers every request with one line of plain text and serves no files. The ingress of the cluster handles HTTPS, so Caddy's automatic HTTPS and its admin API are off. You change what it does by editing its Caddyfile in a ConfigMap.

## Getting started

1. In Zeabur OSS, open the `caddy` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `caddy.example.com`.
2. The page shows the text `Hello from Caddy deployed on Zeabur OSS!`. There is no sign-in, and the template creates no Secret.
3. To serve something else, see Configuration.

## Configuration

### Change what Caddy does

The whole Caddyfile is in ConfigMap `caddy`, under the key `Caddyfile`. Caddy reads it only at start. Open the project's **Objects** page, open ConfigMap `caddy`, switch to the YAML view, click **Edit**, change it, then review and apply. Then click **Restart** at the top of the `caddy` service page.

The root filesystem is read-only. Keep the global options block with `admin off` and `auto_https off`, and keep the site address `:8080` with its braces. The key `health.caddyfile` answers the health checks on port 2020. Leave it as it is, and use another port for your own sites. See [The Caddyfile](https://caddyserver.com/docs/caddyfile) in the Caddy docs.

### Forward requests to another service

Replace the `respond` line with a `reverse_proxy` line that names a Service in the same namespace:

```caddyfile
:8080 {
  reverse_proxy my-app:3000
}
```

See [reverse_proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy) in the Caddy docs.

## Troubleshooting

### The page shows 502 or does not load

Open the `caddy` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is ready and Caddy forwards requests, check the service it forwards to. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### The new Pod does not start after an edit

Caddy refuses to start when the Caddyfile has an error. The old Pod keeps serving until the new one is ready, so the site stays up. Open the **Logs** tab of the `caddy` service, pick the new replica with the selector at the top, and read the error Caddy logged. Fix the ConfigMap on the **Objects** page, then click **Restart** again. See [Command line](https://caddyserver.com/docs/command-line#caddy-validate) in the Caddy docs for `caddy validate`.
