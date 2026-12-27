## 简介

Local Path Provisioner 把每个卷建成单个节点磁盘上的一个目录。StorageClass `local-path` 会等第一个使用这个 claim 的 Pod 调度后才绑定，所以卷就在那个 Pod 所在的节点上。

它几乎不增加 CPU、内存或磁盘负担，适合小型集群和单副本的工作负载，例如单个数据库。k3s 和 KubeSolo 已内置同名的 StorageClass；RKE2，或用 `--disable=local-storage` 启动的 k3s，才需要安装这个组件。

## 安装前准备

- **只在一个节点上。** 卷存在一个节点上，使用它的 Pod 永远在那里运行。节点丢失时，数据也会一起丢失。
- **没有复制，也没有快照。** 请自己备份数据，例如用数据库本身的备份功能，或用 Velero、K8up。
- **容量不会强制限制。** claim 请求的大小不是配额，卷可能把节点的磁盘用满。

## 使用方法

三个设置控制这个 class：

- `nodePathMap`：每个节点上存放卷的目录。默认的 `/var/lib/rancher/k3s/storage` 是 k3s 使用的路径。RKE2 请设成 `/var/lib/rancher/rke2/storage`，或设成空间更大的磁盘上的路径。
- `storageClass.defaultClass`：设成 `true` 会让 `local-path` 成为默认 StorageClass，没指定 class 的 claim 就会用它。集群已有默认 class 时，保持 `false`。
- `storageClass.reclaimPolicy`：`Delete`（默认）会在 claim 删除时移除卷的目录。设成 `Retain` 则把数据留在节点上，直到你自己移除。

检查这个 class：

```sh
kubectl get storageclass local-path
```

## 移除

移除组件会删除 StorageClass 和 provisioner。已有的卷和数据会留在节点上，但之后删除 claim 时，因为已没有程序负责清理，它的卷和目录会留下来。

## 故障排除

### claim 一直是 Pending

这个 class 会等 Pod 使用 claim。先确认有 Pod 挂载它（`kubectl describe pvc <name>`），再检查 provisioner：`kubectl -n local-path-provisioner get pods`，并用 `kubectl -n local-path-provisioner logs deploy/local-path-provisioner` 查看日志。
