## 简介

这个模板运行一个由 MariaDB Operator 管理的 MariaDB 数据库。创建时你可以选版本、卷大小和资源。卷用集群默认的 StorageClass。

模板运行 MariaDB 12.3，这是长期支持的版本系列，用一个以 digest 固定的镜像，新的数据库会拿到目录列出的最新小版本。目录换成更新的小版本时，现有的数据库会保留原本的镜像，要等你更新它才会换。MariaDB 11.8 也能用：把版本输入项设为 11.8 的镜像，它要符合输入项的格式，也就是 `docker.io/mariadb:<版本>@sha256:<digest>`。

数据库名称是 `app`，所有者是用户 `app`。Operator 会生成 `app` 和 `root` 的密码。

## 开始使用

1. 在 Zeabur 开源版的项目里打开这个数据库。**概览**显示它已就绪，就启动好了。数据库没有域名，也没有网页。
2. 同一个项目里的应用程序连到以数据库命名的 Service，例如 `mariadb`，端口 `3306`，数据库用 `app`，用户用 `app`。在**概览**的**连接**区块可以看到**主机**、**端口**、**数据库**和**用户名**，点密码旁的**显示**就能读取密码。要把这些值当成变量交给应用程序，点同一区块的**连接到服务**。
3. Operator 把 `app` 的密码放在机密 `<名称>-app`，例如 `mariadb-app`，键是 `password`。项目里没有服务把它当成变量读取，所以用 kubectl 读取：

   ```sh
   kubectl -n <namespace> get secret mariadb-app -o jsonpath='{.data.password}' | base64 -d
   ```

   `root` 的密码在机密 `<名称>-root`，键是 `password`。`root` 只用来管理服务器，不要给应用程序用。

## 配置

### 查看数据库用哪个镜像

在 Zeabur 开源版打开数据库，**概览**里的版本就是它现在运行的版本。用 kubectl 的话：

```sh
kubectl -n <namespace> get mariadb <name> -o jsonpath='{.spec.image}'
```

### 更新到新的小版本

在 Zeabur 开源版打开数据库的设置。目录列出它这个版本更新的小版本时，设置里会出现**更新到**那个版本。数据库会用新的镜像重新启动，所以只有一个成员的数据库会短暂停止。不用 Zeabur 开源版的话，把 MariaDB 的 `spec.image` 设成新的镜像，连同 digest。Operator 维持默认的更新策略 `ReplicasFirstPrimaryLast`：一次重新启动一个副本，最后才是主要。见 Operator 文档的 [Updates](https://github.com/mariadb-operator/mariadb-operator/blob/main/docs/updates.md)。

### 运行不止一个成员

模板只创建一个成员。要加副本，在同一次编辑里，把 MariaDB 的 `spec.replicas` 设成数量，`spec.replication.enabled` 设成 `true`。只改其中一个，Operator 会拒绝。在 Zeabur 开源版，到数据库的设置改成员数。见 Operator 文档的 [Replication](https://github.com/mariadb-operator/mariadb-operator/blob/main/docs/replication.md)。

### 备份数据

在 Zeabur 开源版打开数据库，到**备份** → **设置备份**，就能定期备份到 S3 存储桶。想马上拿一份，点数据库页面右上角的**更多**，再点**导出**。浏览器会下载一个用 `mariadb-dump` 做出的转储文件。见[设置 S3 备份](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups)和[下载数据库转储文件](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump)。

### 从 11.8 换到 12.3

先备份数据。接着把 MariaDB 的 `spec.updateStrategy.mariadbAutoUpgradeEnabled` 设成 `true`，之后再把 `spec.image` 设成 12.3 的镜像。服务器重新启动时会运行 `mariadb-upgrade`。不支持从 12.3 换回 11.8：请把备份恢复到一个新的 11.8 数据库。见 Operator 文档的 [Server updates](https://github.com/mariadb-operator/mariadb-operator/blob/main/docs/updates.md#server-updates) 和 MariaDB 文档的 [Upgrading MariaDB](https://mariadb.com/docs/server/server-management/install-and-upgrade-mariadb/upgrading)。
