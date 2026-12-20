## 简介

这个模板运行一个由 MOCO Operator 管理的 MySQL 8.4 数据库。创建时你可以选成员数、卷大小和资源。有三个或五个成员时，其中一个是主节点，其他的是副本，主节点故障时接手。

模板用 digest 固定 MySQL 镜像，目录会把它换成 MySQL 8.4 最新的小版本。已经在运行的数据库会留在原来的镜像，直到你改了它 `MySQLCluster` 的镜像。MOCO 接着一次重新启动一个成员，等集群恢复正常，才重新启动下一个。只有一个成员的数据库会短暂停止。MySQL 不能换回旧的镜像。

名为 `<名称>-app-setup` 的 Job，例如 `mysql-app-setup`，会创建数据库 `app` 和用户 `app`，这个用户只有这个数据库的权限。

## 开始使用

1. 在 Zeabur 开源版的项目里打开这个数据库。**概览**显示它已就绪，就启动好了。数据库没有域名，也没有网页。
2. 同一个项目里的应用程序连到以数据库名称命名、前面加上 `moco-`、后面加上 `-primary` 的 Service，例如 `moco-mysql-primary`，端口 `3306`，数据库用 `app`，用户用 `app`。在**概览**的**连接**区块可以看到**主机**、**端口**、**数据库**和**用户名**，点密码旁的**显示**就能读取密码。要把这些值当成变量交给应用程序，点同一区块的**连接到服务**。
3. 用户 `app` 的密码在机密 `<名称>-app`（例如 `mysql-app`）的 `password`。没有 Zeabur 开源版的话，用 kubectl 读取：

   ```sh
   kubectl -n <namespace> get secret <name>-app -o jsonpath='{.data.password}' | base64 -d
   ```

   MOCO 把自己的管理员密码放在机密 `moco-<名称>`，例如 `moco-mysql`。不要把它们交给应用程序。

## 配置

### 查看数据库用哪个镜像

用 kubectl 的话，`MySQLCluster` 会显示 `mysqld` 容器的镜像：

```sh
kubectl -n <namespace> get mysqlcluster <name> -o jsonpath='{.spec.podTemplate.spec.containers[0].image}'
```

### 换到较新的小版本

先做备份。再把 `mysqld` 容器的镜像设成这个模板最新版本里的镜像，连同 digest：

```sh
kubectl -n <namespace> patch mysqlcluster <name> --type=json \
  -p '[{"op":"replace","path":"/spec/podTemplate/spec/containers/0/image","value":"<image>"}]'
```

MOCO 会先重新启动副本，最后才是主节点，而且重新启动主节点之前，会先把主节点移到别的成员。见 MOCO 文档的 [Upgrading mysqld](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/upgrading.md) 和 [RollingUpdate strategy](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/rolling-update-strategy.md)。

### 备份数据

在 Zeabur 开源版打开数据库，到**备份** → **设置备份**，就能定期备份到 S3 存储桶。想马上拿一份，点数据库页面右上角的**更多**，再点**导出**。浏览器会下载一个用 `mysqldump` 做出的文件。见[设置 S3 备份](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups)和[下载数据库转储文件](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump)。

删除 `MySQLCluster` 时，MOCO 也会删除它的卷。见 MOCO 文档的 [Deleting the cluster](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/usage.md#deleting-the-cluster)。

## 故障排除

### 安装后应用程序连不上

MOCO 先启动 MySQL，接着 Job `<名称>-app-setup` 才创建用户 `app`，这要花几分钟。用 `kubectl -n <namespace> get mysqlcluster <name>` 查看数据库，用 `kubectl -n <namespace> get job <name>-app-setup` 查看 Job。见 MOCO 文档的 [Cluster status](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/usage.md#cluster-status)。
