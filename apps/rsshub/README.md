## Introduction

[RSSHub](https://github.com/DIYgod/RSSHub) turns websites, social feeds, and APIs into RSS, Atom, or JSON feeds that any feed reader (such as the `miniflux` template) can subscribe to.

This template runs one stateless RSSHub instance with in-memory caching and an access key enabled by default, using the slim official image without bundled Chromium.

## Getting started

1. In Zeabur OSS, open the `rsshub` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**; it is the domain you entered in the install form.
2. Read the generated access key from Secret `rsshub-secrets`, key `access-key`. Open **Variables**, click `rsshub-secrets` under **From config files and secrets**, and click the eye icon next to `access-key`. Without Zeabur OSS, read Secret `rsshub-secrets`, key `access-key`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret rsshub-secrets -o jsonpath='{.data.access-key}' | base64 -d
   ```

3. Pick a route from the [RSSHub route directory](https://docs.rsshub.app/routes/popular) and append `?key=<access-key>` when adding it to your feed reader:

   ```text
   https://<your domain>/github/issue/zeabur-oss/catalog?key=<access-key>
   ```

## Configuration

### Share a feed without exposing the master key

Instead of `?key=<access-key>`, RSSHub accepts `?code=<code>`, where `<code>` is the MD5 hash of `<route path><access-key>` (for example, `/github/issue/zeabur-oss/catalog<access-key>`). A `code` works only for that exact path. See [Access Control Configuration](https://docs.rsshub.app/deploy/config#access-control-configurations).

### Add upstream tokens or cookies

Some routes need an API token or site cookie (for example `GITHUB_ACCESS_TOKEN`) for private data or higher rate limits. Add those environment variables on the **Variables** tab of the `rsshub` service. See [Route-specific Configurations](https://docs.rsshub.app/deploy/config#route-specific-configurations).

### Enable headless-browser routes

The slim `diygod/rsshub` image omits Chromium. If a route requires browser rendering, deploy the `browserless` template in the same namespace and set `PUPPETEER_WS_ENDPOINT` on the `rsshub` service (for example `ws://browserless:3000?token=<browserless-token>`).

## Troubleshooting

### The page shows 502 or does not load

In Zeabur OSS, open the `rsshub` service. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica keeps restarting, open **Deployments**, then **Events**. If the events show `OOMKilled`, raise **Maximum memory** in **Settings** → **Compute**. See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/).

If the domain or its certificate stays pending, see [Add public domains and HTTPS](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting).

### A feed route returns 403 Authentication failed

This template turns on `ACCESS_KEY` by default. Opening `/` works without credentials, while every feed route (and `/healthz`) requires `?key=<access-key>` or `?code=<code>`. Read `access-key` from Secret `rsshub-secrets` as shown in **Getting started**.
