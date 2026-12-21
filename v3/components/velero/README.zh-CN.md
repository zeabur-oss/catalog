## 简介

Velero 把 Kubernetes 对象备份到 S3 兼容存储，也能还原。想备份、还原整个项目时就装它。数据库备份不需要它。

Velero 绑定 `cluster-admin`，能读取并还原集群里所有的对象，所以只给管理员使用。没有任何 Pod 是特权模式。CSI 快照是关闭的，也不运行节点代理，所以备份只有对象，不含卷里的文件。数据请用数据库 Operator 自己的备份。Velero 会把 Secret 原样存进备份，所以安装时会生成一个密钥，让 S3 服务器加密每个备份对象（SSE-C）。

## 安装前准备

先在集群外准备一个 S3 存储桶，存储服务要支持通过 HTTPS 使用 SSE-C。备份放在集群里的话，集群一坏，备份也跟着没了。安装不需要任何设置：Velero 启动时没有备份存储位置。

## 使用方法

在 Zeabur 开源版打开**集群** → **备份**，选一个 S3 目的地作为备份存储位置、设置计划、执行备份与还原。详见[备份集群并从备份还原](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/backups/)。

不用 Zeabur 的话，把存储桶的密钥写成 AWS 风格的凭证文件（在 `[default]` 配置段里）放进 Secret，再创建存储位置：

```sh
kubectl -n velero create secret generic backup-credentials --from-file=cloud=./credentials
kubectl apply -f - <<'YAML'
apiVersion: velero.io/v1
kind: BackupStorageLocation
metadata: {name: default, namespace: velero}
spec:
  provider: aws
  default: true
  objectStorage: {bucket: my-backups}
  credential: {name: backup-credentials, key: cloud}
  config:
    region: us-east-1
    s3Url: https://s3.example.com
    s3ForcePathStyle: "true"
    customerKeyEncryptionSecret: velero-backup-key/key
YAML
```

如果端点的证书由你自己的 CA 签发，在存储位置的 `spec.objectStorage` 加上 `caCert`，值是 base64 编码的 CA。

生成的密钥也存在它保护的备份里。现在就复制到集群外。没有密钥，就没有人能读取备份。

```sh
kubectl -n velero get secret velero-backup-key -o yaml > velero-backup-key.yaml
```

## 移除

移除 Velero 会删除它的 Deployment。备份和还原会停止。CRD，以及 BackupStorageLocation、Backup、Schedule、Restore 对象会留在集群里。存储桶里的备份和生成的密钥也都会留着。请保管好密钥，读取旧备份时要用。移除前先让运行中的备份跑完。详见[移除组件](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/components/#移除组件)。

### 彻底移除 Velero

重新安装 Velero 时，如果 Helm 报告 Velero CRD 的字段冲突，例如 `conflict with "velero-cli": .spec.versions`，就需要这样做。如果移除前 Velero 的服务器版本比 chart 新，服务器会写入自己更新的 CRD，移除后这些 CRD 还在，就会出现这种冲突。

删除 CRD 会删除集群里所有 Velero 对象，例如 Backup、Schedule、Restore 和 BackupStorageLocation。存储桶里的备份会保留。

先移除 Velero，再删除它的 CRD：

```sh
kubectl delete crd -l component=velero
```

重新安装 Velero，并把存储位置设回同一个存储桶。Velero 会根据存储桶里的备份重新创建 Backup 对象。备份计划需要重新创建。

## 故障排除

### 没有存储位置，备份失败

设置存储位置之前，`kubectl -n velero get backupstoragelocations` 什么都不会列出。在备份页面选一个目的地，或照上面的方式创建一个。

### 备份存储位置连不上

用 `kubectl -n velero get backupstoragelocations` 和 `kubectl -n velero describe backupstoragelocation default` 查看它的状态和消息。再检查存储桶、端点、区域和密钥。Velero 的日志用 `kubectl -n velero logs deploy/velero` 查看。

### 备份结果是 PartiallyFailed

设置了 `defaultVolumesToFsBackup` 的备份会要求复制卷文件，但没有节点代理，Velero 复制不了，所以部分失败。运行 `kubectl -n velero get backups`，再用 `velero backup describe <backup> --details` 查看失败的项目。把那个备份或计划的 `defaultVolumesToFsBackup` 关掉。
