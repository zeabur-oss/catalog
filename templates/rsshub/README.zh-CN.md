## 简介

[RSSHub](https://github.com/DIYgod/RSSHub) 能把网站、社交动态与 API 转换成 RSS、Atom 或 JSON 订阅源，让任何 RSS 阅读器（例如 `miniflux` 模板）订阅。

这个模板运行单个无状态的 RSSHub 实例，使用内存缓存并默认开启访问密钥保护，镜像采用不含内置 Chromium 的官方精简版。

## 开始使用

1. 在 Zeabur 开源版打开 `rsshub` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**，也就是你在安装表单填的域名。
2. 从机密变量 `rsshub-secrets` 的 `access-key` 读取自动生成的访问密钥。打开**变量**，在**来自配置文件和机密变量**点 `rsshub-secrets`，再点 `access-key` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `rsshub-secrets` 的 `access-key`：

   ```sh
   kubectl -n <namespace> get secret rsshub-secrets -o jsonpath='{.data.access-key}' | base64 -d
   ```

3. 到 [RSSHub 路由目录](https://docs.rsshub.app/zh/routes/popular)选一条路由，添加到阅读器时在网址后面加上 `?key=<access-key>`：

   ```text
   https://<你的域名>/github/issue/zeabur-oss/catalog?key=<access-key>
   ```

## 配置

### 不暴露主密钥分享单条订阅源

除了 `?key=<access-key>`，RSSHub 也支持 `?code=<code>`，其中 `<code>` 是 `<路由路径><access-key>`（例如 `/github/issue/zeabur-oss/catalog<access-key>`）的 MD5 哈希值。每组 `code` 只对该条路由有效。详见[访问控制配置](https://docs.rsshub.app/zh/deploy/config#access-control-configurations)。

### 添加上游网站的令牌或 Cookie

部分路由需要 API 令牌或网站 Cookie（例如 `GITHUB_ACCESS_TOKEN`）才能读取内容或提高速率上限。请到 `rsshub` 服务的**变量**选项卡添加对应变量。详见[路由专属配置](https://docs.rsshub.app/zh/deploy/config#route-specific-configurations)。

### 开启无头浏览器路由

精简版 `diygod/rsshub` 镜像不含 Chromium。如果某条路由需要浏览器渲染，可在同一个命名空间部署 `browserless` 模板，并在 `rsshub` 服务设置 `PUPPETEER_WS_ENDPOINT`（例如 `ws://browserless:3000?token=<browserless-token>`）。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `rsshub` 服务，确认**概览**显示副本已就绪，再看**日志**选项卡。副本一直重启时，打开**部署记录**，切换到**事件**。如果事件显示 `OOMKilled`，到**设置** → **计算资源**调高**内存上限**。详见[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

域名或证书一直处于等待中时，看[添加公开域名与 HTTPS](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)的“遇到问题”。

### 订阅源路由返回 403 Authentication failed

这个模板默认开启 `ACCESS_KEY`。首页 `/` 不用凭证就能打开，但所有订阅源路由（以及 `/healthz`）都必须带上 `?key=<access-key>` 或 `?code=<code>`。请按**开始使用**的步骤从机密变量 `rsshub-secrets` 读取 `access-key`。
