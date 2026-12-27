## 简介

[n8n](https://github.com/n8n-io/n8n) 是工作流自动化工具。你用节点把应用和服务串起来，n8n 会按触发条件或计划运行工作流。

这个模板在你的域名后面以队列模式运行 n8n，并附带专属的 PostgreSQL 数据库和 Dragonfly 队列。`n8n` 服务提供编辑器、接收 Webhook 和触发器，并把每次正式执行放进队列。`n8n-worker` 服务从队列取出执行并运行。Code 节点在任务执行器里运行：`n8n` 服务用独立的 `task-runner` Pod，每个 worker Pod 里则各有一个 `task-runner` 容器。所有者账号会在启动时建好，所以不会出现设置界面。

## 开始使用

1. 在 Zeabur 开源版打开 `n8n` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `n8n.example.com`。
2. 用你在安装表单填的所有者邮箱登录。密码从 `n8n` 服务获取：打开**变量**，点击 `OWNER_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `n8n-secrets` 的 `owner-password`：

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.owner-password}' | base64 -d
   ```

3. 把加密密钥另外备份到安全的地方。n8n 用这把密钥加密它保存的凭据。获取方式相同：在**变量**中点击 `N8N_ENCRYPTION_KEY` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `n8n-secrets` 的 `encryption-key`：

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.encryption-key}' | base64 -d
   ```

4. 机密 `n8n-secrets` 里还有 `runner-token`，这是 n8n 和 task runner 彼此信任用的共享机密。它也存着 `redis-password`，是 `n8n-dragonfly` 队列的密码。日常使用两个都不需要。在**变量**标签页的名称是 `N8N_RUNNERS_AUTH_TOKEN` 和 `QUEUE_BULL_REDIS_PASSWORD`。不用 Zeabur 开源版时，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.runner-token}' | base64 -d
   ```

## 配置

### 更换所有者密码

n8n 每次启动都会用安装表单和机密变量设置所有者账号，并在界面里把所有者信息显示为只读。要换密码，在 `n8n` 服务打开**变量**，点击**编辑**，再点击 `OWNER_PASSWORD` 下方的**到机密变量修改**。填入新的 `owner-password`，点击**加入变更**，再点击**保存**。在弹出的窗口点击**一并重启**，然后应用变更。

详见 n8n 文档的 [Change the instance owner email](https://docs.n8n.io/deploy/host-n8n/configure-n8n/change-instance-owner-email)。

### 用 Webhook 调用工作流

Webhook 节点有两个 URL。测试 URL 在你选 Listen for Test Event 时有效，并会在编辑器显示收到的数据。生产 URL 在你发布工作流后有效。两个 URL 都以你的域名开头。详见 n8n 文档的 [Webhook node](https://docs.n8n.io/integrations/builtin/core-nodes/n8n-nodes-base.webhook/)。

### 增加 worker

每个 worker 同时最多运行 10 个执行。要运行更多，调高 `n8n-worker` 服务的副本数。在 Zeabur 开源版，到**设置**修改。每个 worker 都会连接数据库，所以加很多 worker 时要留意数据库的连接数和内存。详见 n8n 文档的 [Queue mode](https://docs.n8n.io/hosting/scaling/queue-mode/)。

你在编辑器里启动的执行在 `n8n` 服务上运行，所以你能看到它执行的过程。触发器、定时任务和正式 Webhook 的执行则在 worker 上运行。

### 备份或迁移数据

n8n 把工作流、凭证和执行记录存在 `n8n-db` 数据库。在队列模式下，工作流保存的文件（例如二进制数据）也存在数据库里。备份要有数据库和加密密钥，要迁到另一个 n8n 时，还要导出工作流和凭证。`n8n-dragonfly` 队列每五分钟和停止时会在自己的卷上保存一份快照，所以重新启动后，还在队列里的执行不会丢失。

1. 备份数据库。在项目中打开 `n8n-db` 数据库。到**备份**配置 S3 备份。想直接拿到文件，点击**更多** → **导出**。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。
2. 留好“开始使用”里的加密密钥。没有它，n8n 读不了已保存的凭证。
3. 导出工作流和凭证。点击 `n8n` 服务页面顶部的**终端**，运行：

   ```sh
   n8n export:workflow --backup --output=/home/node/.n8n/backups/workflows/
   n8n export:credentials --backup --output=/home/node/.n8n/backups/credentials/
   ```

   接着到 `n8n` 服务的**文件**标签页，下载这两个文件夹。不要下载整个卷，文件夹太大会超时。

要迁到另一个 n8n，先在新 `n8n` 服务的**文件**标签页上传这两个文件夹，再用**终端**导入：

```sh
n8n import:workflow --separate --input=<workflows folder>
n8n import:credentials --separate --input=<credentials folder>
```

新的 n8n 必须用同一个加密密钥，否则读不了凭证。做不到时，在 `n8n export:credentials` 加上 `--decrypted`。这个文件里的凭证是明文，导入后要删掉。导出的内容不含用户、执行记录、变量和实例设置。

详见 n8n 文档的 [Back up and restore](https://docs.n8n.io/deploy/host-n8n/keep-n8n-running/backup-and-restore) 和 [Use the command line](https://docs.n8n.io/deploy/host-n8n/configure-n8n/use-the-command-line)。

## 故障排除

### 页面显示 502、打不开或一直重新连接

在 Zeabur 开源版打开 `n8n` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。服务很慢或一直重新连接，也常是内存不够，同样检查**事件**和**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### Code 节点不运行

在编辑器里，Code 节点在 `task-runner` 服务里运行，它用 `runner-token` 连接 n8n。在 Zeabur 开源版打开 `task-runner` 服务，确认**概览**显示副本已就绪，再看**日志**标签页。正式执行时，它们在 worker Pod 的 `task-runner` 容器里运行，请看 `n8n-worker` 服务的**日志**标签页。

详见 n8n 文档的 [Task runners](https://docs.n8n.io/deploy/host-n8n/configure-n8n/set-up-task-runners)。

### 正式执行一直在排队

worker 从 `n8n-dragonfly` 队列取出执行。在 Zeabur 开源版打开 `n8n-worker` 服务，确认**概览**显示副本已就绪，再看**日志**标签页。worker 连接数据库和队列之后才会就绪。连不上队列时，确认 `n8n-dragonfly` 的 Pod 正在运行。
