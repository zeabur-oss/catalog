## 简介

[CLIProxyAPI](https://github.com/router-for-me/CLIProxyAPI) 是 API 代理。客户端把 OpenAI 或 Gemini 格式的请求发给它，它再转给你配置好的模型服务。

这个模板在你的域名后面运行一个 CLIProxyAPI。API 由密钥保护，密钥在部署时自动生成。它没有网页，也不用登录。管理 API 不在域名上。

## 开始使用

如果你填写了其他**机密变量名称**，下文中的 `app-secrets` 都要换成你填的名称，命令里也一样。

1. 在 Zeabur 开源版打开 `cliproxyapi` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，例如 `cliproxyapi.example.com`。
2. 获取 API 密钥。打开**变量**，点击 `API_KEY` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `app-secrets` 的 `api-key`：

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.api-key}' | base64 -d
   ```

3. 把客户端指向 `https://cliproxyapi.example.com/v1`（Gemini 格式的客户端用 `/v1beta`），并把密钥当作 Bearer 令牌发送。没带密钥的调用会得到 `401`。
4. 需要管理密钥时再获取。它是同一个 `app-secrets` 里的 `management-key`，也可以用 kubectl 读取：

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.management-key}' | base64 -d
   ```

API 密钥只管客户端接入。模型服务的凭证要另外配置，见“配置”。

## 配置

### 调用管理 API

管理 API 只接受来自 Pod 内部的调用。Zeabur 开源版没有对应的界面，请先用 `kubectl` 开一条隧道，再把管理密钥当作 Bearer 令牌发送：

```sh
kubectl -n <namespace> port-forward deployment/cliproxyapi 8317:8317 --address 127.0.0.1
curl -H 'Authorization: Bearer <管理密钥>' http://localhost:8317/v8/management/config
```

详见 [Management API v8](https://help.router-for.me/management/apiv8.html)。

### 添加模型服务的凭证文件

上传 CLIProxyAPI 登录命令生成的凭证文件。先开好上一节的隧道：

```sh
curl -X POST -H 'Authorization: Bearer <管理密钥>' \
  -F file=@<凭证文件>.json \
  http://localhost:8317/v8/management/credentials
```

文件存在卷上，重启后仍在。详见 [Management API v8](https://help.router-for.me/management/apiv8.html) 和 [Authentication Directory](https://help.router-for.me/configuration/auth-dir.html)。

通过 `/config` 写入的模型服务密钥只会保留到 Pod 重启，因为模板每次启动都会重新生成配置文件。

### 备份与恢复

- 卷 `cliproxyapi-data`（`/data`）：`/data/auth` 中的服务商凭据。
- `secretName` 指定的 Secret（默认为 `app-secrets`）：缺少 `api-key` 会导致客户端认证失败，管理端还需要 `management-key`。

重启会丢失通过 `/config` 做的修改，请先单独保存。

恢复后用原有密钥查看模型列表。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 管理 API 返回 401 或不再响应

同一个地址连续发错五次密钥，会被封禁约 30 分钟。请确认用的是 `management-key` 的值，不是 `api-key`，并等封禁结束。详见 [Management API v8](https://help.router-for.me/management/apiv8.html)。

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `cliproxyapi` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

不用 Zeabur 开源版时，用 `kubectl -n <namespace> logs deployment/cliproxyapi` 查看日志，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 查看事件。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 请求失败，出现模型服务商的错误

`api-key` 只负责让你的客户端进来，模型服务商要另外有自己的凭证，见“添加模型服务的凭证文件”。请求失败时，先看 `cliproxyapi` 服务的**日志**标签页，再确认三件事。请求里的模型名称要是你添加的某个凭证能用的模型。那个凭证要还有效。它的账号在服务商那里也不能超过频率限制或额度。详见 CLIProxyAPI 文档的 [Authentication Directory](https://help.router-for.me/configuration/auth-dir.html)。
