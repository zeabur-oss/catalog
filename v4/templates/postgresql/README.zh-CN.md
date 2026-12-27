## 简介

这个模板运行一个由 CloudNativePG Operator 管理的 PostgreSQL 数据库。创建时你可以选主版本、成员数、卷大小和资源。

数据库的镜像来自 CloudNativePG 组件附带的 PostgreSQL 镜像目录，不是这个模板。升级 CloudNativePG 组件时，目录会换成每个主版本最新的小版本，每个用这份目录的数据库会一次一个成员，换成新的镜像。只有一个成员的数据库会短暂停止。换主版本不会自动进行：请导出数据，再恢复到新的数据库。

数据库名称是 `app`，所有者是用户 `app`。

## 开始使用

1. 在 Zeabur 开源版的项目里打开这个数据库。**概览**显示它已就绪，就启动好了。数据库没有域名，也没有网页。
2. 同一个项目里的应用程序连到以数据库名称加上 `-rw` 命名的 Service，例如 `postgresql-rw`，端口 `5432`，数据库用 `app`，用户用 `app`。在**概览**的**连接**区块可以看到**主机**、**端口**、**数据库**和**用户名**，点密码旁的**显示**就能读取密码。要把这些值当成变量交给应用程序，点同一区块的**连接到服务**。
3. Operator 还会创建机密 `<名称>-app`，例如 `postgresql-app`。项目里没有服务把它当成变量读取，所以用 kubectl 读取。密码在 `password`：

   ```sh
   kubectl -n <namespace> get secret postgresql-app -o jsonpath='{.data.password}' | base64 -d
   ```

   `uri` 是现成的连接字符串：

   ```sh
   kubectl -n <namespace> get secret postgresql-app -o jsonpath='{.data.uri}' | base64 -d
   ```

   这个数据库没有超级用户登录。请从项目里的应用程序或客户端 Pod 使用连接字符串。

## 配置

### 查看数据库用哪个镜像

在 Zeabur 开源版打开数据库，**概览**里的版本就是它现在运行的版本。用 kubectl 的话，Cluster 的状态会显示 Pod 用的镜像：

```sh
kubectl -n <namespace> get cluster <name> -o jsonpath='{.status.image}'
```

### 决定新的小版本何时进来

数据库跟着镜像目录走，所以升级 CloudNativePG 组件时它会重新启动。升级前先看计划：里面列出会重新启动的数据库，只有一个成员的会特别标示。想让某个数据库固定在一个镜像，就在它的 Cluster 设置 `spec.imageName`，填上要用的镜像和 digest。这个 Cluster 就不再跟着目录。见 CloudNativePG 文档的 [Image catalog](https://cloudnative-pg.io/docs/devel/image_catalog/)。

### 备份数据

在 Zeabur 开源版打开数据库，到**备份** → **设置备份**，就能定期备份到 S3 存储桶。PostgreSQL 的备份需要 Barman Cloud 插件。想马上拿一份，点数据库页面右上角的**更多**，再点**导出**。浏览器会下载一个用 `pg_dump --format=custom` 做出的 `.dump` 文件。见[设置 S3 备份](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups)和[下载数据库转储文件](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump)。

### 换到另一个主版本

用想要的主版本创建一个新的数据库，再用 `pg_dump` 和 `pg_restore` 把数据复制过去。见 PostgreSQL 文档的 [Upgrading](https://www.postgresql.org/docs/current/upgrading.html)。
