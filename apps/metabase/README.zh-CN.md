## 简介

[Metabase](https://www.metabase.com/) 让大家不用写 SQL，也能对数据提问，并把答案放到仪表盘上。数据从你连接的数据库读取。

这个模板在你的域名后面运行开源版的 Metabase，并附带专属的 PostgreSQL 数据库，存放设置、问题和仪表盘。部署时会由设置 Job 建好第一个管理员。

## 开始使用

1. 在 Zeabur 开源版打开 `metabase` 服务。**概览**显示副本已就绪，服务就启动好了。第一次启动时，Metabase 要先准备数据库，可能得等几分钟。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `metabase.example.com`。
2. 设置 Job 会用你在安装表单填的邮箱创建管理员，所以不会出现设置向导。获取密码：在 `metabase` 服务打开**变量**，在**来自配置文件和机密变量**中点击 `metabase-secrets`，再点击 `admin-password` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `metabase-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret metabase-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 用那个邮箱和密码登录。需要的话可以在 Metabase 里改密码。Metabase 只在创建账号时读取这个机密，之后改机密不会改变密码。
4. 在 **Admin settings** 打开 **Databases**，点击 **Add a database**，连接第一个数据源。

## 配置

### 保管加密密钥

Metabase 用 `metabase-secrets` 里 `encryption-key` 的密钥，加密你添加的数据库的连接信息。请自己留一份备份。机密丢了的话，Metabase 就读不回这些信息，要重新输入。详见 Metabase 文档的 [Encrypting your database connection](https://www.metabase.com/docs/v0.65/databases/encrypting-details-at-rest)。

### 连接你的数据

请给 Metabase 一个只能读取的数据库用户。详见 Metabase 文档的 [Adding and managing databases](https://www.metabase.com/docs/v0.65/databases/connecting)。

### 备份数据

Metabase 把问题、仪表盘、用户和设置存在 `metabase-db` 数据库，没有任何数据放在卷上。在项目中打开 `metabase-db`，到**备份**配置 S3 备份。想直接拿到文件，点击**更多** → **导出**。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `metabase` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 出现设置向导

设置 Job 没有完成。请在向导里自己创建管理员，再查看 `metabase-setup` Job 的日志。Metabase 只在还没有任何用户时，才允许调用设置 API。
