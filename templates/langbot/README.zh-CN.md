## 简介

[LangBot](https://github.com/langbot-app/LangBot) 是以大语言模型驱动聊天机器人的平台。它把一个机器人接到 Telegram、Discord、Slack、飞书、钉钉、企业微信、QQ、LINE 等通讯平台，并用你配置好的模型服务商回答。

这个模板在你的域名后面运行 LangBot，另外附带一个运行插件的服务。管理员账号会在第一次启动时替你建好，所以不会出现设置页面。

## 开始使用

1. 在 Zeabur 开源版打开 `langbot` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `langbot.example.com`。
2. 用你在安装表单填的管理员邮箱登录。密码是 `admin-password` 的值。值从 `langbot` 服务获取：打开**变量**，点击 `ADMIN_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret langbot-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 添加模型、创建流水线，再接上机器人。详见“配置”。

机密变量 `langbot-secrets` 里还有 `runtime-token`，是两个服务之间连接用的，日常使用不需要。

## 配置

### 添加模型和机器人

登录后打开**模型**，添加模型服务商和它的 API 密钥。接着在**流水线**选择机器人怎么回答，再到**机器人**接上通讯平台。各平台的做法见 [LangBot 文档](https://docs.langbot.app/)。

### 接收 Webhook

Telegram、Slack、飞书、企业微信等会主动推送消息的平台，会调用你域名上的 Webhook 地址。LangBot 会在机器人的页面显示完整地址，开头是 `https://<你的域名>/bots/`。

### 插件

插件在 `langbot-plugin-runtime` 服务里运行。管理员可以从插件市场或文件安装。插件是第三方代码，只安装你信任的插件。

部分代理工具使用的沙箱需要访问容器运行时，这个模板把它关闭了。

### 修改管理员密码

LangBot 只在第一次启动创建管理员时读取 `admin-password`。之后改机密变量不会改到密码。请登录 LangBot 后在里面修改。

### 备份与恢复

- 卷 `langbot-data`（`/app/data`、`/app/plugins`）：SQLite 数据库、配置和插件。
- 卷 `langbot-plugin-runtime-data`（`/app/data/plugins`、`/app/data/plugin-runtime`）：运行环境中的插件和相关文件。
- Secret `langbot-secrets`：两端的 `runtime-token` 不一致时，插件服务无法连接。

完整备份前请停止 `langbot` 和 `langbot-plugin-runtime`。运行时复制 SQLite 可能导致数据不一致。

需要单独保存 `/app/data` 时，在 `langbot` 运行期间打开**文件**标签页下载。大文件夹可以用 kubectl 复制。

```sh
kubectl -n <namespace> get pods
kubectl -n <namespace> cp <replica>:/app/data ./langbot-data
```

恢复后查看原有机器人的插件列表。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `langbot` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。管理员建好之后副本才会就绪。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 插件加载不了

打开 `langbot-plugin-runtime` 服务，确认副本已就绪，再看两个服务的**日志**标签页。`langbot` 服务连不上插件运行时时，会在日志记下连接错误。

### 机器人没有回应

在 LangBot 打开该机器人，确认它已启用，并使用模型可正常工作的流水线。接着看 `langbot` 服务的**日志**标签页，找平台返回的错误。
