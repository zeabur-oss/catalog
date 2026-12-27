## 简介

[Mattermost](https://mattermost.com/) 是团队聊天服务器，有频道、私信和文件分享。这个模板用的是 Team Edition 镜像，由 Mattermost, Inc. 以 MIT 许可发布。

这个模板只能在 amd64 节点上运行，因为镜像没有 arm64 版本。集群只有 arm64 节点时，`mattermost` 服务会一直等不到节点。

这个模板在你的域名后面运行一个 Mattermost，并附带专属的 PostgreSQL 数据库。文件放在 10 GiB 的卷上。第一次启动时会建好名为 `admin` 的管理员账号。加入需要邀请，插件已关闭。

## 开始使用

1. 在 Zeabur 开源版打开 `mattermost` 服务。**概览**显示副本已就绪，服务就启动好了。第一次启动要先设置数据库，会多等几分钟。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `chat.example.com`。Pod 里的设置容器注册好 `admin` 之后，副本才会就绪，域名才会收到流量。
2. 以 `admin` 登录。密码从 `mattermost` 服务获取：打开**变量**，点击 `ADMIN_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `mattermost-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret mattermost-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 登录后在 Mattermost 里改密码。模板只在第一次创建账号，之后改机密不会改变密码。
4. 创建第一个团队，再邀请大家加入。

## 配置

### 设置电子邮件

Mattermost 默认没有邮件服务器，设好之前，邮件邀请、重置密码和邮件通知都不能用。以 `admin` 登录，打开系统控制台，在 Environment 下填写 SMTP 设置。详见 Mattermost 文档的 [Environment configuration settings](https://docs.mattermost.com/administration-guide/configure/environment-configuration-settings.html)。

### 备份与恢复

- `mattermost-db`：用户、频道和消息。
- 卷 `mattermost-data`（`/mattermost/data`）：消息附件和上传文件。
- Secret `mattermost-secrets`：`admin-password` 用于初始登录。改过密码后还要另存当前的管理员密码。

备份期间先停止 Mattermost，确保文件和数据库的内容一致：

1. 进入 `mattermost` 的**设置** → **备份**，点击**备份这个磁盘**。这需要先安装 K8up，配置一次即可。详见[配置磁盘备份](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/volumes/#配置磁盘备份)。
2. 进入服务的**设置** → **副本与资源**，将**副本数**设为 0，或运行 `kubectl -n <namespace> scale deployment/mattermost --replicas=0`。等服务停止后再继续。
3. 打开 `mattermost-db`，点击**更多** → **导出**。
4. 在磁盘旁点击**立即备份**。检查并应用更改。等磁盘显示**成功**。
5. 全部备份完成后，将**副本数**改回 1。

数据库和磁盘的定时备份在不同时间运行，内容可能对不上。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。

恢复后在频道里找到一条旧消息，确认附件能下载。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `mattermost` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### Pod 启动失败并出现 exec format error

Mattermost Team Edition 镜像只提供 amd64，所以 `mattermost` 服务不能在 arm64 节点上运行。
