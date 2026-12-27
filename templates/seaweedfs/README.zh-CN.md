## 简介

[SeaweedFS](https://github.com/seaweedfs/seaweedfs) 是分布式的文件与对象存储。这个模板把它作为兼容 S3 的对象存储来运行，由 SeaweedFS Operator 管理：一个 master、一个 volume 服务器、一个 filer 和一个 S3 网关，各自运行在自己的 Pod 里。模板会创建名为 `files` 的存储服务。你可以设置用来存放对象的卷大小。

镜像在模板里以摘要值固定。目录更新模板后，新建的存储才会用上 SeaweedFS 新版。已经创建的存储，只有在你更换它的镜像时才会更新。这时每个服务器会一次一个 Pod 重新启动，S3 会短暂停止。

S3 网关从第一次启动就要求密钥。模板会生成一把管理员密钥，它在所有存储桶上什么都能做。

## 开始使用

1. 在 Zeabur 开源版的项目里打开这个对象存储。显示已就绪，就启动好了。它没有域名，也没有网页。
2. 同一个项目里的应用程序连到以存储名称加上 `-s3` 命名的 Service，例如 `files-s3`，端口 `8333`，S3 端点填 `http://files-s3:8333`。请用路径式请求，区域填什么都可以，例如 `us-east-1`。
3. 获取管理员密钥。它在密钥 `seaweedfs-secrets` 里：`access-key` 是访问密钥 ID，`secret-key` 是私有访问密钥。用 kubectl 读取：

   ```sh
   kubectl -n <namespace> get secret seaweedfs-secrets -o jsonpath='{.data.access-key}' | base64 -d
   kubectl -n <namespace> get secret seaweedfs-secrets -o jsonpath='{.data.secret-key}' | base64 -d
   ```

4. 用这把密钥创建存储桶，例如在项目里的 Pod 用 AWS CLI：

   ```sh
   aws --endpoint-url http://files-s3:8333 s3 mb s3://my-bucket
   ```

## 配置

### 为应用程序创建专用密钥

管理员密钥留给自己用，为每个应用程序各建一把只能用它自己存储桶的密钥。用 SeaweedFS Operator 的 `S3Identity`、`S3Credentials`、`S3Policy` 和 `S3PolicyBinding` 对象，或网关的 IAM API，创建身份和策略。请参考 SeaweedFS wiki 的 [S3 Configuration](https://github.com/seaweedfs/seaweedfs/wiki/S3-Configuration)。

### 使用 AWS CLI 或 SDK

SeaweedFS 支持常见的 S3 调用。把端点设成 `-s3` 的 Service，并开启路径式寻址。支持哪些调用，请参考 [AWS CLI with SeaweedFS](https://github.com/seaweedfs/seaweedfs/wiki/AWS-CLI-with-SeaweedFS) 和 [Amazon S3 API](https://github.com/seaweedfs/seaweedfs/wiki/Amazon-S3-API)。

### 备份与恢复

- `files`：各存储桶和访问策略。filer 保存元数据，volume server 保存文件内容。
- Secret `seaweedfs-secrets`：通过 S3 网关管理存储桶需要 `access-key` 和 `secret-key`。

1. 暂停 S3 客户端的写入操作。
2. 用 `aws s3 sync` 或 `rclone` 将每个存储桶复制到独立存储。需要保留的历史版本请单独备份。
3. 恢复时先重建存储桶和策略，再复制对象。

恢复后核对桶内对象名称和校验和。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 写入新的存储桶失败

SeaweedFS 把每个存储桶写进它自己的数据卷，每个 100 MB，模板让每 GiB 存储空间有十个数据卷。每个新的存储桶一次占 7 个，所以小的存储只放得下几个存储桶。请加大存储空间，或少用几个存储桶。请参考 SeaweedFS wiki 的 [Volume Management](https://github.com/seaweedfs/seaweedfs/wiki/Volume-Management)。

### S3 网关没有启动
Operator 等 master、volume 和 filer 服务器就绪后，才会启动网关。检查 Seaweed 和它的 Pod。各服务器需要什么，请参考 [SeaweedFS Operator](https://github.com/seaweedfs/seaweedfs-operator)：

```sh
kubectl -n <namespace> get seaweed files
kubectl -n <namespace> get pods -l app.kubernetes.io/instance=files
```

### 请求失败，响应 AccessDenied

每个请求都需要密钥。检查客户端是否发送 `seaweedfs-secrets` 里的访问密钥和私有密钥，或发送对这个存储桶有权限的应用程序密钥。请参考 SeaweedFS wiki 的 [S3 Credentials](https://github.com/seaweedfs/seaweedfs/wiki/S3-Credentials)。
