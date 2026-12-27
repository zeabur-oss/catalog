## 简介

[Supabase](https://github.com/supabase/supabase) 是开源的 Postgres 开发平台。它为 PostgreSQL 数据库加上 REST API、用户登录、实时更新、文件存储，以及统一管理这些功能的 Studio 管理界面。

这个模板在你的域名后面运行官方 [Docker 部署](https://supabase.com/docs/guides/self-hosting/docker) 的服务。`supabase` 服务是 API 网关，在 `/rest/v1`、`/auth/v1`、`/realtime/v1` 和 `/storage/v1` 提供 API，在域名根路径提供 Studio。网关后面是 `supabase-db`（Supabase 版的 PostgreSQL）、`supabase-auth`、`supabase-rest`、`supabase-realtime`、`supabase-storage`、`supabase-meta` 和 `supabase-studio`。

### 安装前

所有服务合计请求约 0.7 CPU 和 1.5 GiB 内存，高峰时最多可用到 11 CPU 和 7 GiB。集群上至少要预留 2 CPU 和 4 GiB 的空间。模板还会创建三个卷，数据库 10 GiB、上传文件 10 GiB、Studio 保存的 SQL 片段 1 GiB。

模板没有包含 Edge Functions、Logflare 分析与日志管道、图片转换和 Supavisor 连接池。单是 Logflare 就需要自己的数据库，用的内存比其他服务加起来还多，而 Studio 没有它也能运行，只是 Studio 的 **Logs** 页面会是空的。App 通过 API 访问数据库。要直接连接 PostgreSQL，请按**配置**中的做法使用端口转发。

## 开始使用

1. 在 Zeabur 开源版打开 `supabase` 服务。**概览**显示副本已就绪，网关就启动好了。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `supabase.example.com`。第一次启动时数据库要运行首次启动脚本，其他服务会再晚一两分钟才就绪。
2. 打开域名登录 Studio。用户是 `supabase`。密码从 `supabase` 服务获取：打开**变量**，点击 `DASHBOARD_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取：

   ```sh
   kubectl -n <namespace> get secret supabase-secrets -o jsonpath='{.data.dashboard-password}' | base64 -d
   ```

3. 获取 App 要用的 API 密钥。在 Studio 打开 **Project Settings** → **API Keys**。`anon` 密钥给浏览器和 App 用。`service_role` 密钥会跳过 Row Level Security，只能放在服务器上。不用 Studio 时，用 kubectl 从网关读取：

   ```sh
   kubectl -n <namespace> exec deploy/supabase -- cat /keys/anon-key
   kubectl -n <namespace> exec deploy/supabase -- cat /keys/service-role-key
   ```

   Supabase 客户端库的地址填 `https://<你的域名>`，密钥填 `anon` 密钥。

4. 机密变量 `supabase-secrets` 存放模板生成的所有密码和密钥。`jwt-secret` 用来签发 API 密钥和用户会话。`postgres-password` 是数据库角色的密码。`secret-key-base`、`realtime-db-enc-key` 和 `release-cookie` 属于 Realtime，`pg-meta-crypto-key` 属于 postgres-meta，`s3-access-key-id` 和 `s3-access-key-secret` 属于 Storage 的 S3 端点。请把 `jwt-secret` 和 `postgres-password` 另外保存一份在安全的地方。

## 配置

### 开启 Row Level Security

`public` schema 里的每张数据表都能用公开的 `anon` 密钥通过 API 访问。请为每张数据表开启 Row Level Security，并写好策略，限定谁可以读写哪些数据行。Studio 的数据表编辑器默认会为新数据表开启它。详见 Supabase 文档的 [Row Level Security](https://supabase.com/docs/guides/database/postgres/row-level-security)。

### 发送注册邮件

Email 注册是开着的，但没有配置邮件服务器，所以 Supabase 发不出确认邮件，新用户无法确认邮箱。在 `supabase-auth` 服务打开**变量**，点击**编辑**，加上 `GOTRUE_SMTP_HOST`、`GOTRUE_SMTP_PORT`、`GOTRUE_SMTP_USER`、`GOTRUE_SMTP_PASS`、`GOTRUE_SMTP_ADMIN_EMAIL` 和 `GOTRUE_SMTP_SENDER_NAME`。点击**保存**并确认，服务会自动重启。想关闭注册，就把 `GOTRUE_DISABLE_SIGNUP` 设为 `true`。详见 Supabase 文档的 [Configuring SMTP](https://supabase.com/docs/guides/self-hosting/docker#configuring-an-email-server)。

### 更换 Studio 密码

在 `supabase` 服务打开**变量**，点击**编辑**，再点击 `DASHBOARD_PASSWORD` 下方的**到机密变量修改**。填入新的 `dashboard-password`，点击**加入变更**，再点击**保存**。在弹出的窗口点击**保存值**，然后点击 `supabase` 服务页面顶部的**重启**。

### 更换 JWT secret

更换 `jwt-secret` 会改变 `anon` 和 `service_role` 密钥，并登出所有用户。在 `supabase-secrets` 为 `jwt-secret` 填入新的值，再重启 `supabase-auth`、`supabase-rest`、`supabase-realtime`、`supabase-storage`、`supabase-studio` 和 `supabase`，然后把新的 `anon` 密钥换到你的 App。长度至少 32 个字符。

### 连接 PostgreSQL

数据库没有公开的端口。用 kubectl 把它转发到你的电脑，再以 `postgres` 和 `postgres-password` 连接：

```sh
kubectl -n <namespace> port-forward svc/supabase-db 5432:5432
psql 'postgres://postgres@127.0.0.1:5432/postgres'
```

### 备份与恢复

- 卷 `supabase-db`（`/var/lib/postgresql`）：PostgreSQL 数据和 `/var/lib/postgresql/config` 中的自定义配置。
- 卷 `supabase-storage`（`/var/lib/storage`）：上传文件。`STORAGE_BACKEND` 为 `file`，无需备份 `GLOBAL_S3_BUCKET`。
- 卷 `supabase-studio`（`/app/snippets`）：保存的 SQL 片段。
- Secret `supabase-secrets`：令牌校验依赖 `jwt-secret`。Realtime 和 Postgres Meta 还要用 `realtime-db-enc-key`、`secret-key-base` 和 `pg-meta-crypto-key` 处理加密数据。

备份期间先停止 Supabase，确保文件和数据库的内容一致：

1. 进入 `supabase-storage` 和 `supabase-studio` 的**设置** → **备份**，分别为两个磁盘点击**备份这个磁盘**。这需要先安装 K8up，配置一次即可。详见[配置磁盘备份](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/volumes/#配置磁盘备份)。
2. 暂停客户端请求，保持 `supabase-db` 运行。运行 `kubectl -n <namespace> scale deployment supabase supabase-auth supabase-rest supabase-realtime supabase-storage supabase-meta supabase-studio --replicas=0`。也可以进入这些服务的**设置** → **副本与资源**，分别将**副本数**设为 0。等服务都停止后再继续。
3. 单独保存自定义配置。不要直接复制运行中的 PostgreSQL 数据目录。这里的 PostgreSQL 由 Deployment 运行，没有数据库的**备份**标签页。按上面的步骤转发端口，再运行 `pg_dump 'postgres://postgres@127.0.0.1:5432/postgres' --format=custom --file=supabase.dump`。将转储文件保存在集群外。另存其他数据库和角色。
4. 分别在两个磁盘旁点击**立即备份**。检查并应用更改。等两个磁盘都显示**成功**。
5. 全部备份完成后，将各服务的**副本数**改回 1。

在新实例中准备相同的角色和扩展，将数据恢复到空库后再启动其他服务。

要在同一个项目中还原，先用 `pg_restore` 还原数据库，再在**备份**中还原两个磁盘。在另一个项目重新安装时，不会列出这些磁盘备份。要把磁盘还原到新项目，需要原项目的机密变量 `supabase-storage-backup` 和 `supabase-studio-backup`。里面有 S3 密钥和备份密码，删除原项目之前请先另存一份。然后按 [K8up 的还原说明](https://docs.k8up.io/k8up/2.16/how-tos/restore.html)操作。详见 Supabase 文档的 [Backup and restore](https://supabase.com/docs/guides/self-hosting/docker#backups)。

恢复后登录，检查一条记录、一个上传文件和一段 SQL。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

### 数据、删除与回滚

你的数据放在三个卷上：`supabase-db` 放数据库，`supabase-storage` 放上传的文件，`supabase-studio` 放 Studio 保存的 SQL 片段。删除模板会一并删除这些卷和上面所有的数据，请先备份。把镜像换回旧版不会撤销新版运行过的数据库迁移。要回到旧版，请恢复更新前做的备份。

## 故障排除

### Studio 或 API 显示 502 或打不开

在 Zeabur 开源版打开该服务，确认**概览**显示副本已就绪，再看**日志**标签页。先从 `supabase-db` 看起，其他服务会等它，在它就绪前不断重启。如果**部署记录**的**事件**显示 `OOMKilled`，就到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### API 返回 401 Invalid JWT

App 发送的密钥是用另一个 `jwt-secret` 签的，通常发生在更换它或重新安装之后。按**开始使用**中的做法获取当前的 `anon` 密钥。如果你更换过 `jwt-secret`，请确认**更换 JWT secret** 列出的服务都重启过。

### Studio 的 Logs 页面是空的

模板没有包含 Logflare 分析服务，所以 Studio 没有日志可以显示。请在 Zeabur 开源版各服务的**日志**标签页查看。
