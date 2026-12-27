## 简介

[Open WebUI](https://github.com/open-webui/open-webui) 是大语言模型的聊天界面。你把它连上模型服务商，大家就能在浏览器里和模型对话。

这个模板在你的域名后面运行 Open WebUI，并附带供 pipeline 使用的 `pipeline` 服务。注册功能已关闭，也还没有连接任何模型服务商。

## 开始使用

如果你填写了其他**机密变量名称**，下文中的 `app-secrets` 都要换成你填的名称，命令里也一样。

1. 在 Zeabur 开源版打开 `open-webui` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `chat.example.com`。
2. 用你在安装表单填的管理员邮箱登录。密码从 `open-webui` 服务获取：打开**变量**，点击 `WEBUI_ADMIN_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `app-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Open WebUI 在第一次启动、还没有任何用户时创建管理员账号。之后改机密不会改变密码，要改请在 Open WebUI 里改。
4. 注册功能已关闭，其他用户由管理员创建。
5. 添加模型服务商。请见“配置”。
6. 机密 `app-secrets` 里还有两个日常使用不需要的字段。`session-key` 是网页界面的密钥，`pipeline-key` 是网页界面调用 `pipeline` 服务用的 API 密钥。在**变量**标签页的名称是 `WEBUI_SECRET_KEY` 和 `OPENAI_API_KEY`。不用 Zeabur 开源版时，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.session-key}' | base64 -d
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.pipeline-key}' | base64 -d
   ```

## 配置

### 添加模型服务商

以管理员登录，打开 Settings，再到 Connections（管理员区域）。在 Manage OpenAI API Connections 旁选 Add Connection。填入服务商兼容 OpenAI 的 API 地址和 API 密钥，再保存。OpenAI 的地址是 `https://api.openai.com/v1`。详见 Open WebUI 文档的 [OpenAI](https://docs.openwebui.com/getting-started/quick-start/connect-a-provider/starting-with-openai)。

模板启动 Open WebUI 时，把 `ENABLE_PERSISTENT_CONFIG` 设为 `false`。这对你改的设置有什么影响，请见“故障排除”。

### 备份与恢复

- 卷 `open-webui-data`（`/app/backend/data`）：SQLite 数据库、聊天记录和上传文件。
- 卷 `pipeline-data`（`/app/pipelines`）：流水线代码和配置。
- `secretName` 指定的 Secret（默认为 `app-secrets`）：保留 `session-key` 以免登录失效。两端 `pipeline-key` 不一致会导致连接失败。

先停止 `open-webui` 和 `pipeline`，运行中复制 SQLite 可能导致数据不一致。

恢复后查看历史对话，并运行一条已有流水线。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502、打不开或一直重新连接

在 Zeabur 开源版打开 `open-webui` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。服务很慢或一直重新连接，也常是内存不够，同样检查**事件**和**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 在管理员设置里改的设置，重启后不见了

`ENABLE_PERSISTENT_CONFIG` 设为 `false` 时，Open WebUI 每次启动都读取环境变量里的设置。你可以在管理员设置里编辑，但改动不会被保存。重启后请再改一次。详见 Open WebUI 文档的 [Environment variable configuration](https://docs.openwebui.com/reference/env-configuration)。
