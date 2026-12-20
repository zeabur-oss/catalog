## 简介

这个模板运行一个由 Percona Operator for MongoDB 管理的 MongoDB 副本集。创建时你可以选版本、成员数、卷大小和资源，也可以选 Operator 要不要自己更新数据库。卷用集群默认的 StorageClass。

默认是 MongoDB 8.0，一个以 digest 固定的 Percona Server for MongoDB 镜像，也就是 Percona 针对目录安装的 Operator 版本所推荐的小版本。MongoDB 7.0 也能用：把版本输入项设为同一个 Percona 版本的 7.0 镜像（含 digest），并把自动更新输入项设为 `7.0-recommended` 或 `disabled`。成员数输入项可填 `1`、`3` 或 `5`。

数据库名称是 `app`，用户 `app` 只能读写这个数据库。Operator 会生成 `app` 和它自己系统用户的密码。

### 安装之前

- Percona Server for MongoDB 采用 SSPL-1.0 许可，这份许可并未通过 OSI 认可。把数据库提供给别人之前，先读[许可](https://www.mongodb.com/legal/licensing/server-side-public-license)的第 13 节。
- 每个成员的 init 容器运行 Operator 的镜像。这个镜像以 UBI 10 为基础，amd64 节点需要支持 x86-64-v3 的 CPU。
- 每个成员需要自己的节点：Operator 不会把同一个副本集的两个成员放在同一个节点。集群有三个或五个节点时，才选三个或五个成员。

## 开始使用

1. 在 Zeabur 开源版的项目里打开这个数据库。**概览**显示它已就绪，就启动好了。数据库没有域名，也没有网页。
2. 同一个项目里的应用程序连到以数据库命名、后面加上 `-rs0` 的 Service，例如 `mongodb-rs0`，端口 `27017`，数据库用 `app`，用户用 `app`。在**概览**的**连接**区块可以看到**主机**、**端口**、**数据库**和**用户名**，点密码旁的**显示**就能读取密码。要把这些值作为变量交给应用程序，点同一区块的**接到服务**。连接字符串长这样：

   ```text
   mongodb://app:<password>@mongodb-rs0:27017/app?replicaSet=rs0&authSource=app
   ```

3. Operator 把 `app` 的密码放在机密变量 `<名称>-custom-user-secret`，例如 `mongodb-custom-user-secret`，键是 `app`。没有 Zeabur 开源版的话，用 kubectl 读取：

   ```sh
   kubectl -n <namespace> get secret mongodb-custom-user-secret -o jsonpath='{.data.app}' | base64 -d
   ```

   Operator 把它自己系统用户（例如 `databaseAdmin`）的密码放在机密变量 `<名称>-secrets`。不要给应用程序用。

## 配置

### 自动更新

输入项**自动更新**决定 `PerconaServerMongoDB` 的 `spec.upgradeOptions.apply`：

- `8.0-recommended` 和 `7.0-recommended` 会开启更新。请用跟你设的版本一样的那个。第一次启动时，以及之后每天 UTC 02:00，Operator 会向 Percona 的版本服务（`check.percona.com`）查询这个主版本推荐的小版本，并把 `spec.image` 设为它。它设置的镜像只有标签、没有 digest。查询会发送数据库的 ID、Kubernetes 版本、平台、集群大小和开启了哪些功能。如果这里选的主版本跟 **MongoDB 版本**不同，数据库会以这个输入项的主版本启动。
- `disabled` 会关闭更新。Operator 不会发送任何东西给 Percona，数据库会保留原本的镜像，直到你更新它。目录的组件已经关掉 Operator 的遥测。

之后要开启或关闭更新，改 `spec.upgradeOptions.apply`。在 Zeabur 开源版，用数据库的设置。详见 Operator 文档的 [Upgrade the database](https://docs.percona.com/percona-operator-for-mongodb/update-db.html)。

镜像改变时，Operator 的 `SmartUpdate` 会一次重新启动一个次要成员，接着让主要成员退位，再重新启动它。只有一个成员的数据库会短暂停止。

### 查看数据库用哪个镜像

在 Zeabur 开源版打开数据库，**概览**里的版本就是它现在运行的版本。用 kubectl 的话：

```sh
kubectl -n <namespace> get perconaservermongodb <name> -o jsonpath='{.spec.image}'
```

### 更新到新的小版本

自动更新关闭时，在 Zeabur 开源版打开数据库的设置。目录列出它这个版本更新的小版本时，设置会提供**更新到**那个版本。没有 Zeabur 开源版的话，把 `PerconaServerMongoDB` 的 `spec.image` 设为带 digest 的镜像。只用 Percona 版本服务针对这个 Operator 版本列出的版本，见 `https://check.percona.com/versions/v1/psmdb-operator/1.23.1`。

### 备份数据

在 Zeabur 开源版打开数据库，到**备份** → **设置备份**，就能按计划备份到 S3 存储桶。模板里的 `spec.backup` 默认关闭，Percona Backup for MongoDB 的镜像已经固定。详见[设置 S3 备份](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups)和 Operator 文档的 [Backups](https://docs.percona.com/percona-operator-for-mongodb/backups.html)。

### 从 7.0 换到 8.0

先备份数据。接着在同一次编辑里，把 `spec.image` 设为 8.0 的镜像；如果开着自动更新，也把 `spec.upgradeOptions.apply` 设为 `8.0-recommended`。模板把 `spec.upgradeOptions.setFCV` 设为 `false`，所以功能兼容版本会保持 7.0，直到你自己调高。详见 Operator 文档的 [Upgrade the database](https://docs.percona.com/percona-operator-for-mongodb/update-db.html) 和 MongoDB 文档的 [Upgrade a replica set to 8.0](https://www.mongodb.com/docs/manual/release-notes/8.0-upgrade-replica-set/)。
