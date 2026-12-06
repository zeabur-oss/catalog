## 简介

Longhorn 是块存储，会把每个卷复制到其他节点。节点故障时卷仍在，会跟着 Pod 换到别的节点，也能原地扩容。单节点集群上副本没有其他节点可去，但仍能用到可扩容的卷和快照。KubeSolo 不能装。

这个组件会安装 `longhorn` 和 `longhorn-local` 两个存储类，两个都不是默认类：K3s 上默认仍是 `local-path`。要让 `longhorn` 成为默认类，请设置 `persistence.defaultClass`，例如在没有 `local-path` 的 RKE2 上。

Longhorn 在每个节点运行特权 Pod。这些 Pod 会从主机挂载 `/dev`、`/proc`、`/boot`、`/etc` 和 `/var/lib/longhorn`，并管理整个集群的 Pod、PersistentVolume 和存储类。Longhorn UI 没有登录验证，也没有 Ingress，而且 NetworkPolicy 不让其他 Pod 连到。

## 安装前准备

先把每个节点准备好：

- open-iscsi，`iscsid` 要在运行，`iscsi_tcp` 模块要加载。
- NFSv4 客户端，供 ReadWriteMany 卷和 NFS 备份使用。
- `bash`、`curl`、`findmnt`、`grep`、`awk`、`blkid` 和 `lsblk`。
- 如果运行了 `multipathd`，要把 Longhorn 的磁盘加入黑名单，见 [Longhorn 的 multipath 说明](https://longhorn.io/kb/troubleshooting-volume-with-multipath/)。

在节点上运行 `longhornctl check preflight` 可以检查。安装后，`kubectl -n longhorn-system get nodes.longhorn.io` 也会在各节点的状况中显示同样的结果。

## 使用方法

在 Zeabur 开源版添加卷时，在**存储类**中选择**多副本磁盘**。详见[选择存储类](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/volumes/#选择存储类)。在 Zeabur 开源版之外，把 PVC 的 `storageClassName` 设为 `longhorn`：

```yaml
apiVersion: v1
kind: PersistentVolumeClaim
metadata: {name: data, namespace: <namespace>}
spec:
  accessModes: [ReadWriteOnce]
  storageClassName: longhorn
  resources:
    requests: {storage: 1Gi}
```

要打开 Longhorn UI，运行 `kubectl -n longhorn-system port-forward svc/longhorn-frontend 8080:80`，再访问 `http://localhost:8080`。详见 [Longhorn 文档](https://longhorn.io/docs/1.13.0/)。

### 选 `longhorn` 还是 `longhorn-local`

- `longhorn` 会为每个卷保留 `defaultSettings.defaultReplicaCount` 份副本，每份在不同节点上。数据必须扛过节点故障、而且别处没有副本时选它，例如只有一个实例的数据库。
- `longhorn-local` 只保留一份副本，放在运行 Pod 的节点上（`dataLocality: strict-local`）。写入不经过网络，所以不会产生节点之间的流量。数据丢了也无妨、或数据本身会自己复制时选它：指标、日志、构建缓存，或有两个以上实例的数据库。VictoriaMetrics 和 Zeabur Builder 都有对应的设置。

取舍在于：`longhorn-local` 卷只存在一个节点的磁盘上。那个节点宕机时，Pod 无法换到其他节点启动，只能等它恢复。磁盘坏了，数据就没了。和 `local-path` 不同的是，`longhorn-local` 卷仍有容量上限、可以扩容，也能创建快照。

PVC 的存储类无法更改。要把数据迁到另一个类，请创建新的 PVC 再复制数据。

### 副本数

`defaultSettings.defaultReplicaCount` 是新建 `longhorn` 卷的副本数，默认为 `1`。Longhorn 建议三个以上节点用 3，两个节点用 2。节点加入或离开时请跟着调整。新的值只应用到之后创建的卷，每个卷各自保留自己的副本数。要调整已有的卷，请在 Longhorn UI 打开它并修改副本数。节点比副本少时，卷照样能挂载，节点加入后再补上缺少的副本。

## 移除

移除 Longhorn 会删除所有卷和里面的数据。先备份，并让所有工作负载离开 Longhorn 卷。Longhorn 要先确认才会卸载：

```sh
kubectl -n longhorn-system patch -p '{"value": "true"}' --type=merge lhs deleting-confirmation-flag
```

`longhorn-static` 存储类会保留，因为 Longhorn 创建它时没有设置所有者，要自己删除。详见[移除组件](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/components/#移除组件)。

## 故障排除

### 节点不是 Ready

运行 `kubectl -n longhorn-system get nodes.longhorn.io`。节点的 Ready 状况会写出它缺什么，例如 open-iscsi、NFS 客户端或内核模块。到那个节点上补装缺少的项目。

### 卷一直是降级状态，或挂载不上

用 `kubectl -n longhorn-system get pods` 检查 Pod，再查看 `kubectl -n longhorn-system get volumes.longhorn.io`。节点比副本少的集群，在更多节点加入前，卷会用较少的副本运行。
