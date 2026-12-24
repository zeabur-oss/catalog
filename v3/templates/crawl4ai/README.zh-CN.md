## 简介

[Crawl4AI](https://github.com/unclecode/crawl4ai) 用真正的浏览器打开网页，再转成 AI 模型容易读懂的 Markdown。应用通过 HTTP 调用。它也能截图、生成 PDF、在后台抓取大量网页，AI 智能体则可以通过 MCP 使用。

这个模板在你的域名后面运行一个 Crawl4AI 服务器。每次调用都要带令牌，令牌在部署时自动生成。

This product includes software developed by UncleCode (https://x.com/unclecode) as part of the Crawl4AI project (https://github.com/unclecode/crawl4ai).

## 开始使用

1. 在 Zeabur 开源版打开 `crawl4ai` 服务。**概览**显示副本已就绪，就可以使用了。第一次启动要下载超过 2 GB 的镜像，可能需要几分钟。域名在**网络**标签页的**公开域名**中。
2. 获取令牌。打开**变量**标签页，点击 `CRAWL4AI_API_TOKEN` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `crawl4ai-secrets` 的 `api-token`：

   ```sh
   kubectl -n <namespace> get secret crawl4ai-secrets -o jsonpath='{.data.api-token}' | base64 -d
   ```

3. 把一个网页转成 Markdown。换成你的域名和令牌：

   ```sh
   curl https://crawl4ai.example.com/md \
     -H "Authorization: Bearer <token>" \
     -H "Content-Type: application/json" \
     -d '{"url": "https://example.com"}'
   ```

   响应里的 `markdown` 就是网页内容。

想在浏览器试用，就打开域名的 `/playground`，在上方填入令牌，再点击 **Set**。

同一个项目里的应用不需要域名，加上这些变量就能连接：

```sh
CRAWL4AI_URL=http://crawl4ai:11235
CRAWL4AI_API_TOKEN=<token>
```

## 配置

### 让 AI 智能体通过 MCP 连接

在智能体里加入这个地址，并带上请求头 `Authorization: Bearer <token>`。以 Claude Code 为例：

```sh
claude mcp add --transport sse crawl4ai https://crawl4ai.example.com/mcp/sse \
  --header "Authorization: Bearer <token>"
```

### 让 AI 模型回答网页的问题

`/llm` 和 `/md` 的 `llm` 筛选方式要用到 AI 服务。打开**变量**标签页，加入服务与模型的名称，还有密钥：

```sh
LLM_PROVIDER=openai/gpt-6-luna
LLM_API_KEY=your-key
```

详见 Crawl4AI 文档的 [LLM 配置](https://docs.crawl4ai.com/core/self-hosting/)。

### 同时打开更多网页

服务器最多同时打开 10 个网页，其余的会等待。十个大型网页大约用 2.5 GB 内存，上限是 4 GB。想打开更多，先到**设置** → **计算资源**调高**内存上限**，再修改 `crawl4ai-config` 文件里 `pool` 的 `max_pages`，然后重启服务。

## 故障排除

### 调用时收到 401

请求头必须是 `Authorization: Bearer <token>`，值就是 `CRAWL4AI_API_TOKEN`。

### 调用时收到“URL blocked”

Crawl4AI 只会打开公开网址，私有网络和集群里的服务都会被拒绝。

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `crawl4ai` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
