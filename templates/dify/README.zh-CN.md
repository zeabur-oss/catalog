## 简介

[Dify](https://github.com/langgenius/dify) 是构建 LLM 应用的平台。你在网页编辑器里设计工作流、智能体和对话应用，再发布成网页应用或 API。

这个模板在你的域名后面运行 Dify，包含 API、后台任务进程、插件服务、代码沙箱、PostgreSQL 和队列。Dify 把文档和上传的文件存在你在安装表单填写的 S3 兼容存储。

## 开始使用

1. 在 Zeabur 开源版打开 `dify` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，例如 `dify.example.com`。Dify 的其他服务（例如 `dify-api`）也要就绪。
2. 获取初始化密码。打开 `dify-api` 服务的**变量**，点击 `INIT_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `dify-secrets` 的 `init-password`：

   ```sh
   kubectl -n <namespace> get secret dify-secrets -o jsonpath='{.data.init-password}' | base64 -d
   ```

3. 打开 `https://dify.example.com/install`。Dify 会先要求输入初始化密码，别人就无法抢先占用这个实例。输入密码后，创建管理员账号。
4. 用刚创建的账号登录 `https://dify.example.com`。

`dify-secrets` 里其他的字段（`app-key`、`redis-password` 和 `sandbox-key`）是 Dify 自己的服务使用，请不要外泄。

## 配置

### 添加模型服务

连上模型服务之前，Dify 没有任何模型可用。在 Dify 打开 Integrations > Model Provider，安装你要用的服务，点 Add API Key，输入你的密钥。Dify 会先检查密钥，通过后才让这个服务可用。详见 [Model Providers](https://docs.dify.ai/en/use-dify/workspace/model-providers)。

### 备份与恢复

- `dify-db`：账号、应用、设置和插件记录分布在 `dify` 和 `dify_plugin` 两个库中，请一起备份到 S3。
- `storageBucket`：`S3_BUCKET_NAME` 指定的存储桶保存了文档、上传文件和模型加密密钥。
- 卷 `dify-api-storage`（`/app/api/storage`）：API 写入本地的文件。
- 卷 `dify-plugin-storage`（`/app/storage`）：插件安装文件。
- Secret `dify-secrets`：解密 OAuth 凭据、验证令牌和文件链接都需要 `app-key`。
- `storageSecret` 指定的 Secret：访问存储桶需要 `access-key` 和 `secret-key`。如使用私有 CA，还要保留 `storageCASecret` 对应 Secret 的 `ca.crt`。

备份期间先停止 Dify，确保文件和数据库的内容一致：

1. 打开 `dify-db`，在**备份**中配置 S3 备份。数据库可能会重启。进入 `dify-api` 和 `dify-plugin` 的**设置** → **备份**，分别为两个磁盘点击**备份这个磁盘**。这需要先安装 K8up，配置一次即可。详见[配置磁盘备份](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/volumes/#配置磁盘备份)。
2. 运行 `kubectl -n <namespace> scale deployment dify-beat dify-api --replicas=0`。也可以进入这些服务的**设置** → **副本与资源**，分别将**副本数**设为 0。等服务都停止后再继续。
3. 等 `dify-worker` 处理完 `dify-dragonfly` 的任务，无需备份空队列。
4. 再将 `dify-worker` 和 `dify-plugin` 的**副本数**设为 0，或运行 `kubectl -n <namespace> scale deployment dify-worker dify-plugin --replicas=0`。等两个服务都停止。
5. 在 `dify-db` 的**备份**中点击**立即备份**并应用，两个数据库都会备份。也复制存放上传文件的 S3 存储桶。等数据库备份完成后再继续。
6. 分别在两个磁盘旁点击**立即备份**。检查并应用更改。等两个磁盘都显示**成功**。
7. 备份完成后，确认队列为空，先将 `dify-plugin` 和 `dify-worker` 的**副本数**改回 1，再将 `dify-api` 和 `dify-beat` 的**副本数**改回 1。

数据库和磁盘的定时备份在不同时间运行，内容可能对不上。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和 Dify 文档的 [SECRET_KEY](https://docs.dify.ai/en/self-host/configuration/environments)。

恢复时先让应用连接独立的私有存储桶，确认队列为空，再按上面的顺序启动服务。

恢复后在已有应用里检查文档和插件，并核对任务有无遗漏或重复。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `dify` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。服务变慢或一直重新连接时，打开**用量**标签页，出现**接近内存上限**就用同样的方式调高上限。`dify` 把请求转给 `dify-api` 和 `dify-web`，所以这两个服务和 `dify-worker` 也用同样的方式检查。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

不用 Zeabur 开源版时，用 `kubectl -n <namespace> logs deployment/dify` 查看日志，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 查看事件。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
