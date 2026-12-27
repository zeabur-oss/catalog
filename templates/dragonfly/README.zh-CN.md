## 简介

这个模板运行一个由 Dragonfly Operator 管理的 Dragonfly 数据库。Dragonfly 是存放在内存里的数据库，使用 Redis 协议，所以 Redis 的客户端和库都能用。创建时你可以选成员数、快照卷大小和资源。

Dragonfly 的镜像来自 Dragonfly Operator 组件，不是这个模板。把组件升级到带有新 Dragonfly 镜像的版本时，每个用这个模板创建的数据库都会换成新的镜像并重新启动：先是副本，最后是主要。只有一个成员的数据库会短暂停止。

Dragonfly 采用 BUSL-1.1 许可，不是开源。你不能把它作为托管服务或内存数据库产品提供给别人。见[许可条款](https://github.com/dragonflydb/dragonfly/blob/main/LICENSE.md)。

## 开始使用

1. 在 Zeabur 开源版的项目里打开这个数据库。**概览**显示它已就绪，就启动好了。数据库没有域名，也没有网页。
2. 同一个项目里的应用程序连到以数据库名称命名的 Service，例如 `dragonfly`，端口 `6379`，用密码登录，不用用户名。在**概览**的**连接**区块可以看到**主机**和**端口**，点密码旁的**显示**就能读取密码。要把这些值当成变量交给应用程序，点同一区块的**连接到服务**。
3. 密码存放在机密 `<名称>-auth`（例如 `dragonfly-auth`）的 `password`。用 kubectl 读取：

   ```sh
   kubectl -n <namespace> get secret <name>-auth -o jsonpath='{.data.password}' | base64 -d
   ```

   客户端用 `redis://:<password>@dragonfly:6379` 这样的地址连接。

## 配置

### 查看数据库用哪个镜像

用 kubectl 的话，数据库的 StatefulSet 会显示 Pod 用的镜像：

```sh
kubectl -n <namespace> get statefulset <name> -o jsonpath='{.spec.template.spec.containers[0].image}'
```

### 决定新的镜像何时进来

数据库跟着 Dragonfly Operator 组件走，所以组件升级到新的 Dragonfly 镜像时，它会重新启动。升级前先看计划。想让某个数据库固定在一个镜像，就在它的 Dragonfly 设置 `spec.image`，填上要用的镜像和 digest。这个数据库就不再跟着组件。见 Dragonfly 文档的 [Dragonfly configuration](https://www.dragonflydb.io/docs/managing-dragonfly/operator/dragonfly-configuration)。

### 快照

每个成员每小时和停止时，都会把快照存到自己的卷，启动时再加载最新的一份。快照不算备份：它和成员在同一个卷上。Zeabur 开源版没有提供 Dragonfly 的备份。见 Dragonfly 文档的 [Saving backups](https://www.dragonflydb.io/docs/managing-dragonfly/backups)。

### 内存和线程

Dragonfly 每个 CPU 运行一个线程，每个线程至少要 256 MB 的数据上限。每个成员给 2 个 CPU 时，数据上限至少设成 `512mb`，每个成员的内存要比数据上限大，例如 `768Mi`。见 Dragonfly 文档的 [Flags](https://www.dragonflydb.io/docs/managing-dragonfly/flags)。

### 备份与恢复

- `dragonfly`：各成员的快照分别存放在自己的卷上，挂载路径请查看对应成员的配置。
- Secret `dragonfly-auth`：`password` 不匹配会导致客户端认证失败。

缓存可以重新生成。需要保留数据时，暂停写入，把下一份完整快照另存到集群外。Dragonfly 没有**备份**标签页。

先把快照放入成员的空卷，再启动服务。

恢复后查看已有键的值和过期时间。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)
