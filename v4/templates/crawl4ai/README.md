## Introduction

[Crawl4AI](https://github.com/unclecode/crawl4ai) opens web pages in a real browser and returns them as Markdown that an AI model can read well. Your apps call it over HTTP. It can also take screenshots, make PDFs and crawl many pages in the background, and AI agents can use it through MCP.

This template runs one Crawl4AI server behind your domain. Every call needs a token that is generated at deploy time.

This product includes software developed by UncleCode (https://x.com/unclecode) as part of the Crawl4AI project (https://github.com/unclecode/crawl4ai).

## Getting started

1. In Zeabur OSS, open the `crawl4ai` service. When **Overview** shows its replica as ready, the server is up. The first start downloads an image of more than 2 GB, so it can take a few minutes. The domain is on the **Networking** tab under **Public domains**.
2. Get the token. Open **Variables** and click the eye icon next to `CRAWL4AI_API_TOKEN`. Without Zeabur OSS, read Secret `crawl4ai-secrets`, key `api-token`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret crawl4ai-secrets -o jsonpath='{.data.api-token}' | base64 -d
   ```

3. Turn a page into Markdown. Put in your domain and the token:

   ```sh
   curl https://crawl4ai.example.com/md \
     -H "Authorization: Bearer <token>" \
     -H "Content-Type: application/json" \
     -d '{"url": "https://example.com"}'
   ```

   The answer has the text in `markdown`.

To try it in a browser, open `/playground` on your domain, enter the token at the top and click **Set**.

An app in the same project needs no domain. Give it these variables:

```sh
CRAWL4AI_URL=http://crawl4ai:11235
CRAWL4AI_API_TOKEN=<token>
```

## Configuration

### Connect an AI agent through MCP

Add this address to your agent, with the header `Authorization: Bearer <token>`. For Claude Code:

```sh
claude mcp add --transport sse crawl4ai https://crawl4ai.example.com/mcp/sse \
  --header "Authorization: Bearer <token>"
```

### Let an AI model answer questions about a page

`/llm` and the filter `llm` of `/md` need an AI provider. Open the **Variables** tab and add the provider with a model, and its key:

```sh
LLM_PROVIDER=openai/gpt-6-luna
LLM_API_KEY=your-key
```

See [LLM configuration](https://docs.crawl4ai.com/core/self-hosting/) in the Crawl4AI docs.

### Open more pages at once

The server opens up to 10 pages at the same time, and more pages wait. Ten large pages use about 2.5 GB of memory, and the limit is 4 GB. To open more, raise **Maximum memory** under **Settings** → **Compute** first, then change `max_pages` under `pool` in the `crawl4ai-config` file and restart the service.

## Troubleshooting

### A call answers 401

The header must be `Authorization: Bearer <token>`, with the value of `CRAWL4AI_API_TOKEN`.

### A call answers "URL blocked"

Crawl4AI opens only public addresses. It refuses private networks and the services in your cluster.

### The page shows 502 or does not load

Open the `crawl4ai` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
