## 简介

[LibreChat](https://github.com/danny-avila/LibreChat) 是 AI 模型的聊天应用。大家登录后和模型对话，也能搜索自己的对话。

这个模板在你的域名后面运行 LibreChat，用 MongoDB 存数据，Meilisearch 做搜索，并以含 pgvector 的 PostgreSQL 检索文档。聊天和文档嵌入都使用你在安装表单选的 OpenAI API 密钥。

## 开始使用

如果你填写了其他**机密变量名称**，下文中的 `app-secrets` 都要换成你填的名称，命令里也一样。

1. 在 Zeabur 开源版打开 `librechat` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，例如 `chat.example.com`。
2. 模板在部署时用你在安装表单填的管理员邮箱创建管理员账号。获取它的密码。打开**变量**，点击 `BOOTSTRAP_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `app-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 用管理员邮箱和这个密码登录。公开注册已关闭，其他人无法自行注册。之后再改机密，不会重置已有账号的密码。

`app-secrets` 里其他的字段（`mongo-password`、`jwt-secret`、`jwt-refresh-secret`、`creds-key`、`creds-iv` 和 `meili-key`）是 LibreChat 自己的服务使用。请在数据存在期间一直保留。

## 配置

### 更换 OpenAI API 密钥

密钥在你安装时选的机密变量里，key 是 `OPENAI_API_KEY`。在 `librechat` 服务打开**变量**，点击**编辑**，再点击 `OPENAI_API_KEY` 下方的**到机密变量修改**。填入新的 `OPENAI_API_KEY`，点击**加入变更**，再点击**保存**。在弹出的窗口点击**一并重启**，然后应用变更。`librechat` 和 `rag-api` 都用这把密钥，两个服务会一起重启。

详见 [OpenAI](https://www.librechat.ai/docs/configuration/pre_configured_ai/openai)。

### 备份与恢复

- `mongodb`：账号和聊天记录。还原时需要原来的 MongoDB 用户 Secret。
- `rag-db`：文档向量。
- 卷 `librechat-data`（`/app/data`、`/app/uploads`、`/app/client/public/images`、`/app/skill`）：应用数据、上传文件、图片和技能。
- 卷 `data-meilisearch-0`（`/meili_data`）：搜索索引。
- `secretName` 指定的 Secret（默认为 `app-secrets`）：`creds-key` 和 `creds-iv` 用于解密凭据。缺少 `meili-key` 会影响搜索。
- `providerSecret` 指定的 Secret：模型请求需要 `OPENAI_API_KEY`。

备份期间先停止 LibreChat，确保文件和数据库的内容一致：

1. 进入 `librechat` 和 `meilisearch` 的**设置** → **备份**，分别为两个磁盘点击**备份这个磁盘**。这需要先安装 K8up，配置一次即可。详见[配置磁盘备份](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/volumes/#配置磁盘备份)。
2. 运行 `kubectl -n <namespace> scale deployment librechat rag-api --replicas=0`。也可以进入这些服务的**设置** → **副本与资源**，分别将**副本数**设为 0。等服务都停止后再继续。
3. 将 Meilisearch 导出文件保存到集群外。
4. 运行 `kubectl -n <namespace> scale statefulset/meilisearch --replicas=0`，等 Meilisearch 停止后再备份磁盘，避免复制时索引发生变化。
5. 依次打开 `mongodb` 和 `rag-db`，分别点击**更多** → **导出**。
6. 分别在两个磁盘旁点击**立即备份**。检查并应用更改。等两个磁盘都显示**成功**。
7. 全部备份完成后，将各服务的**副本数**改回 1。

数据库和磁盘的定时备份在不同时间运行，内容可能对不上。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。

恢复后搜索历史对话，使用已有凭据检索文档。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `librechat` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。服务变慢或一直重新连接时，打开**用量**标签页，出现**接近内存上限**就用同样的方式调高上限。聊天正常但文件搜索失败时，用同样的方式检查 `rag-api` 服务。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

不用 Zeabur 开源版时，用 `kubectl -n <namespace> logs deployment/librechat` 查看日志，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 查看事件。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 对话或文件搜索失败，出现模型服务商的错误

对话和文档嵌入都用你在安装表单选的机密变量里的 `OPENAI_API_KEY`。请求失败时，先看 `librechat` 服务的**日志**标签页。文件搜索失败时，也看 `rag-api` 服务。再确认三件事。密钥要有效。你选的模型要在这把密钥的可用范围内。你的账号在 OpenAI 也不能超过频率限制或额度。详见 LibreChat 文档的 [OpenAI](https://www.librechat.ai/docs/configuration/pre_configured_ai/openai)。
