## Introduction

This template runs a headless Chrome that [OpenClaw](https://docs.openclaw.ai/tools/browser/remote) or another service drives through the Chrome DevTools protocol (CDP).

The browser is for one trusted owner. It has no web page, no sign-in and no token. Every service in the same project can control the browser, so deploy it only in a project where you trust every service. Other projects can connect only if you allow them in the project's settings.

## Getting started

1. In Zeabur OSS, open the `openclaw-sandbox-browser` service. When **Overview** shows its replica as ready, the service is up. It has no domain.
2. If the project isn't isolated from other projects, the client's Pod needs this label. Pods of the OpenClaw template already have it:

   ```yaml
   templates.zeabur.com/openclaw-browser-sandbox-client: "true"
   ```
3. From that pod, use this address as the CDP endpoint:

   ```text
   http://openclaw-sandbox-browser:9222
   ```

   Anyone who can connect has full control of the browser.

## Configuration

### Connect OpenClaw

Set `browser.profiles.<name>.cdpUrl` to the address above and make that profile the default:

```json5
{
  browser: {
    enabled: true,
    defaultProfile: "sandbox",
    profiles: {
      sandbox: { cdpUrl: "http://openclaw-sandbox-browser:9222" },
    },
  },
}
```

With an `http://` address, OpenClaw finds the WebSocket endpoint through `/json/version`. See [Remote and hosted browsers](https://docs.openclaw.ai/tools/browser/remote).

## Troubleshooting

### The browser restarts or stops answering

In Zeabur OSS, open the `openclaw-sandbox-browser` service. Check that **Overview** shows its replica as ready, then read the **Logs** tab. Open **Deployments**, then **Events**. If the events show `OOMKilled`, raise **Maximum memory** in **Settings** → **Compute**. See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/).

### The client cannot connect

Check that the client is in the same project and uses `http://openclaw-sandbox-browser:9222`. If the project isn't isolated from other projects, also check that the client's Pod has the label from Getting started. See [Remote and hosted browsers](https://docs.openclaw.ai/tools/browser/remote).
