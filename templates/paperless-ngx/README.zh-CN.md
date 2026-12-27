## 简介

[Paperless-ngx](https://docs.paperless-ngx.com/) 是文档归档系统。你上传扫描件和文档，它用 OCR 识别文字，之后可以用搜索、标签和往来对象找回来。

这个模板在你的域名后面运行一个 Paperless-ngx，并附带专属的 PostgreSQL 数据库和 Dragonfly 队列。文档放在 20 GiB 的卷上。公开注册已关闭，第一次启动时会建好名为 `admin` 的管理员账号。

## 开始使用

1. 在 Zeabur 开源版打开 `paperless-ngx` 服务。**概览**显示副本已就绪，服务就启动好了。第一次启动要几分钟。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `paperless.example.com`。
2. 以 `admin` 登录。密码从 `paperless-ngx` 服务获取：打开**变量**，点击 `PAPERLESS_ADMIN_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `paperless-ngx-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret paperless-ngx-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 登录后在 Paperless-ngx 里改密码。Paperless-ngx 不会改已存在账号的密码，所以之后改机密不会改变密码。
4. 用上传按钮上传第一份文档。

同一个机密还有 `secret-key`（用来签署会话）和 `redis-password`（队列的密码）。登录用不到它们。

## 配置

### 设置 OCR 语言

输入项 `ocrLanguage` 设置 Paperless-ngx 预期文档使用的语言，用 Tesseract 的代码，例如 `eng` 或 `deu+eng`。镜像内置英文、德文、意大利文、西班牙文和法文。其他语言要在启动时另外安装，模板不会这样做。详见 Paperless-ngx 文档的 [`PAPERLESS_OCR_LANGUAGE`](https://docs.paperless-ngx.com/configuration/#PAPERLESS_OCR_LANGUAGE)。

### 创建 API 令牌

打开用户菜单，进入 **My Profile**，创建 API 验证令牌。把令牌放在 `Authorization` 头里发送：

```sh
curl -H "Authorization: Token <token>" https://paperless.example.com/api/documents/
```

详见 Paperless-ngx 文档的 [The REST API](https://docs.paperless-ngx.com/api/)。

### 备份与恢复

- `paperless-ngx-db`：`paperless` 库中的文档记录和标签。
- 卷 `paperless-ngx-media`（`/usr/src/paperless/media`）：原件和归档文件。
- 卷 `paperless-ngx-data`（`/usr/src/paperless/data`）：搜索索引和分类模型。
- Secret `paperless-ngx-secrets`：已有会话的签名需要 `secret-key` 验证。

备份期间先停止 Paperless-ngx，确保文件和数据库的内容一致：

1. 进入 `paperless-ngx` 的**设置** → **备份**，分别为两个磁盘点击**备份这个磁盘**。这需要先安装 K8up，配置一次即可。详见[配置磁盘备份](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/volumes/#配置磁盘备份)。
2. 暂停接收文档，等 `paperless-ngx-dragonfly` 的任务处理完。空队列无需备份。
3. 停机前把 `consume` 和 `export` 这两个临时目录中的剩余文件另存到别处。
4. 进入服务的**设置** → **副本与资源**，将**副本数**设为 0，或运行 `kubectl -n <namespace> scale deployment/paperless-ngx --replicas=0`。等服务停止后再继续。
5. 打开 `paperless-ngx-db`，点击**更多** → **导出**。
6. 分别在两个磁盘旁点击**立即备份**。检查并应用更改。等两个磁盘都显示**成功**。
7. 全部备份完成后，将**副本数**改回 1。

数据库和磁盘的定时备份在不同时间运行，内容可能对不上。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。

恢复后按标签查找一份文档，检查原件和归档版本能否打开。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `paperless-ngx` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 页面显示 Bad Request (400)

Paperless-ngx 只接受你在安装表单填的域名。请用那个域名打开网站，不要用 IP 地址或其他名称。
