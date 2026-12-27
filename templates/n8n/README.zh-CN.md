## 简介

[n8n](https://github.com/n8n-io/n8n) 是工作流自动化工具。你用节点把应用和服务串起来，n8n 会按触发条件或计划运行工作流。

这个模板在你的域名后面运行一个 n8n，并附带专属的 PostgreSQL 数据库。Code 节点在独立的 `task-runner` Pod 里运行。所有者账号会在启动时建好，所以不会出现设置界面。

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

4. 机密 `n8n-secrets` 里还有 `runner-token`，这是 n8n 和 task runner 彼此信任用的共享机密。日常使用不需要它。在**变量**标签页的名称是 `N8N_RUNNERS_AUTH_TOKEN`。不用 Zeabur 开源版时，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.runner-token}' | base64 -d
   ```

## 配置

### 更换所有者密码

n8n 每次启动都会用安装表单和机密变量设置所有者账号，并在界面里把所有者信息显示为只读。要换密码，在 `n8n` 服务打开**变量**，点击**编辑**，再点击 `OWNER_PASSWORD` 下方的**到机密变量修改**。填入新的 `owner-password`，点击**加入变更**，再点击**保存**。在弹出的窗口点击**一并重启**，然后应用变更。

详见 n8n 文档的 [Change the instance owner email](https://docs.n8n.io/deploy/host-n8n/configure-n8n/change-instance-owner-email)。

### 用 Webhook 调用工作流

Webhook 节点有两个 URL。测试 URL 在你选 Listen for Test Event 时有效，并会在编辑器显示收到的数据。生产 URL 在你发布工作流后有效。两个 URL 都以你的域名开头。详见 n8n 文档的 [Webhook node](https://docs.n8n.io/integrations/builtin/core-nodes/n8n-nodes-base.webhook/)。

### 备份与恢复

- `n8n-db`：工作流、凭据和执行历史。
- 卷 `n8n-data`（`/home/node/.n8n`）：配置和工作流文件，包括 `/home/node/.n8n/binaryData`。数据库和导出的工作流都不包含这些文件。
- Secret `n8n-secrets`：n8n 需要原来的 `encryption-key` 才能解密已有凭据。

备份期间先停止 n8n，确保文件和数据库的内容一致：

1. 进入 `n8n` 的**设置** → **备份**，点击**备份这个磁盘**。这需要先安装 K8up，配置一次即可。详见[配置磁盘备份](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/volumes/#配置磁盘备份)。
2. 运行 `kubectl -n <namespace> scale deployment n8n task-runner --replicas=0`。也可以进入这些服务的**设置** → **副本与资源**，分别将**副本数**设为 0。等服务都停止后再继续。
3. 打开 `n8n-db`，点击**更多** → **导出**。
4. 在磁盘旁点击**立即备份**。检查并应用更改。等磁盘显示**成功**。
5. 全部备份完成后，将各服务的**副本数**改回 1。

数据库和磁盘的定时备份在不同时间运行，内容可能对不上。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。

要恢复 `binaryData`，请在**备份**中还原 `n8n-data` 磁盘。详见 n8n 文档的 [Binary data environment variables](https://docs.n8n.io/hosting/configuration/environment-variables/binary-data/)。

只有迁移到另一个 n8n 时才需要导出工作流和凭证。启动 `n8n` 服务后，在终端运行：

```sh
n8n export:workflow --backup --output=/home/node/.n8n/backups/workflows/
n8n export:credentials --backup --output=/home/node/.n8n/backups/credentials/
```

在**文件**标签页下载这两个文件夹，每个文件夹会下载为一个 `.tar` 文件。解压后，在新 `n8n` 服务的**文件**标签页创建两个文件夹，把文件分别上传进去。然后在终端运行：

```sh
n8n import:workflow --separate --input=<workflows folder>
n8n import:credentials --separate --input=<credentials folder>
```

新的 n8n 必须用同一个加密密钥，否则读不了凭证。做不到时，在 `n8n export:credentials` 加上 `--decrypted`。这个文件里的凭证是明文，导入后要删掉。导出的内容不含用户、执行记录、变量和实例设置。

详见 n8n 文档的 [Back up and restore](https://docs.n8n.io/deploy/host-n8n/keep-n8n-running/backup-and-restore) 和 [Use the command line](https://docs.n8n.io/deploy/host-n8n/configure-n8n/use-the-command-line)。

恢复后查看一条历史执行记录，用已保存的测试凭据运行工作流。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502、打不开或一直重新连接

在 Zeabur 开源版打开 `n8n` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。服务很慢或一直重新连接，也常是内存不够，同样检查**事件**和**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### Code 节点不运行

Code 节点在 `task-runner` 服务里运行，它用 `runner-token` 连接 n8n。在 Zeabur 开源版打开 `task-runner` 服务，确认**概览**显示副本已就绪，再看**日志**标签页。

详见 n8n 文档的 [Task runners](https://docs.n8n.io/deploy/host-n8n/configure-n8n/set-up-task-runners)。
