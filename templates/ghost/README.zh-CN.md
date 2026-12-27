## 简介

[Ghost](https://github.com/TryGhost/Ghost) 是用来运营博客和付费邮件通讯的发布平台。这个模板在你的域名后面运行 Ghost 6，搭配由 MOCO 运行的 MySQL 数据库。

Ghost 通过你在安装表单填写的 SMTP 服务器发送登录邮件和系统邮件。

## 开始使用

1. 在 Zeabur 开源版打开 `ghost` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，例如 `blog.example.com`。管理后台在这个域名的 `/ghost`。
2. 设置容器会用你填写的邮箱创建站点所有者。Ghost 确认账号已建好后，网站才会接收访问请求。要获取初始密码，请在 `ghost` 服务打开**变量**，点击 `OWNER_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `ghost-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret ghost-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 打开管理后台，用所有者邮箱和这个密码登录。

如果初始化中断，容器会先检查站点是否已有所有者。每次请求最多等待 10 秒，10 分钟内仍无法确认时，Kubernetes 会重启设置容器。已经改过密码的用户请用新密码登录。

机密 `ghost-mysql-app` 的 `password` 是 Ghost 连接时用的 MySQL 用户 `ghost` 的密码。MOCO 自己的管理员密码放在 `moco-ghost-mysql`。

## 配置

### 发送邮件通讯

SMTP 只负责系统邮件。要把文章作为邮件通讯发出去，Ghost 需要批量发信服务，目前只支持 Mailgun。在管理后台打开邮件通讯的邮件设置，输入你的 Mailgun API 密钥。详见 [Newsletters](https://docs.ghost.org/newsletters) 和 [Why do I have to set up Mailgun?](https://docs.ghost.org/faq/mailgun-newsletters)。

### 备份与恢复

- `ghost-mysql`：文章、会员和站点设置。
- 卷 `ghost-data`（`/var/lib/ghost/content`）：图片、主题和其他上传文件。
- Secret `ghost-mysql-app`：`password` 与 MySQL 用户 `ghost` 的密码不一致会导致连接失败。
- Secret `ghost-secrets`：`admin-password` 用于初始登录。改过密码后还要另存当前的管理员密码。
- `smtpSecret` 指定的 Secret：启用了 SMTP 时，发送系统邮件需要 `username` 和 `password`。

备份期间先停止 Ghost，确保文件和数据库的内容一致：

1. 进入 `ghost` 的**设置** → **备份**，点击**备份这个磁盘**。这需要先安装 K8up，配置一次即可。详见[配置磁盘备份](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/volumes/#配置磁盘备份)。
2. 进入服务的**设置** → **副本与资源**，将**副本数**设为 0，或运行 `kubectl -n <namespace> scale statefulset/ghost --replicas=0`。等服务停止后再继续。
3. 打开 `ghost-mysql`，点击**更多** → **导出**。
4. 在磁盘旁点击**立即备份**。检查并应用更改。等磁盘显示**成功**。
5. 全部备份完成后，将**副本数**改回 1。

Ghost 导出的 JSON 包含文章和设置。自托管网站的图片不包含在内。数据库和磁盘的定时备份在不同时间运行，内容可能对不上。详见 Zeabur 开源版文档的[创建、备份与还原数据库](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和 Ghost 文档的 [Exporting content and data](https://ghost.org/help/exports/)。

恢复后查看一篇旧文章的配图和主题。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

### 更换数据库密码

Ghost 从 `ghost-mysql-app` 读取密码，但 MySQL 自己也存了一份。只改机密的话，Ghost 会连不上数据库。要先以 `moco-writable` 在 MySQL 里改。

把 `<namespace>` 换成你的命名空间，在 Bash 或 zsh 运行以下命令。输入新密码后按 Enter，输入时屏幕不会显示密码。只能用英文字母、数字、`_` 和 `-`。

```sh
(
  ns='<namespace>'
  IFS= read -rs new_password || exit 1
  case "$new_password" in ''|*[^a-zA-Z0-9_-]*) echo 'Use only A-Z a-z 0-9 _ -' >&2; exit 1 ;; esac
  {
    kubectl -n "$ns" get secret moco-ghost-mysql -o go-template='{{.data.WRITABLE_PASSWORD | base64decode}}{{"\n"}}' &&
    cat <<SQL
ALTER USER 'ghost'@'%' IDENTIFIED BY '$new_password';
SQL
  } | kubectl -n "$ns" exec -i moco-ghost-mysql-0 -c mysqld -- sh -ec '
    IFS= read -r MYSQL_PWD
    export MYSQL_PWD
    exec mysql -h127.0.0.1 -umoco-writable'
)
```

命令成功后，在 `ghost-mysql-app` 里为 `password` 填入同一个值，检查后应用，再点击 `ghost` 服务页面顶部的**重启**。

## 故障排除

### 安装后 Ghost 一直重启

MOCO 启动 MySQL、任务 `ghost-mysql-app-setup` 建好 `ghost` 用户之前，Ghost 连不上数据库。这需要几分钟，在那之前 Ghost 会一直重启。用 `kubectl -n <namespace> get mysqlcluster ghost-mysql` 查看数据库，用 `kubectl -n <namespace> get job ghost-mysql-app-setup` 查看任务。

### 登录邮件或系统邮件发不出去，出现连接超时

有些主机会封锁对外的 SMTP 端口。请改用你的邮件服务和网络都允许的 SMTP 端口。详见 [Configuration](https://docs.ghost.org/config)。

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `ghost` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。服务变慢或一直重新连接时，打开**用量**标签页，出现**接近内存上限**就用同样的方式调高上限。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

不用 Zeabur 开源版时，用 `kubectl -n <namespace> logs statefulset/ghost` 查看日志，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 查看事件。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
