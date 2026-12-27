## 简介

[Langfuse](https://langfuse.com/) 会记录 LLM 应用的每个请求，让你查看提示词、回答、token 数、费用和花费的时间，也能管理提示词和给回答评分。

这个模板会运行网页界面、worker、PostgreSQL、存放追踪记录的 ClickHouse、Dragonfly 队列，以及存放文件的 SeaweedFS。安装完就有你的账号、一个项目和它的 API 密钥。

所有服务合计会预留 2.3 GiB 内存。没有流量时大约使用 1.3 GiB，追踪记录多或查询量大时会更高。请使用至少有 4 GiB 内存的服务器。

## 开始使用

1. 在 Zeabur 开源版打开 `langfuse` 服务。**概览**显示副本已就绪，Langfuse 就启动好了。第一次启动要创建数据表，需要两到四分钟。域名在**网络**标签页的**公开域名**，例如 `langfuse.example.com`。
2. 获取密码。打开**变量**，点击 `LANGFUSE_INIT_USER_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `langfuse-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret langfuse-secrets -o jsonpath='{.data.password}' | base64 -d
   ```
3. 打开域名，用安装时填的邮箱和这个密码登录。项目 **My project** 已经建好。
4. 获取项目的 API 密钥。这段命令会打印应用要用的变量。应用在同一个 Zeabur 项目时，地址用 `http://langfuse:3000`，在其他地方时用你的域名：

   ```sh
   key() { kubectl -n <namespace> get secret langfuse-secrets -o jsonpath="{.data.$1}" | base64 -d; }
   echo "LANGFUSE_PUBLIC_KEY=pk-lf-$(key public-key)"
   echo "LANGFUSE_SECRET_KEY=sk-lf-$(key secret-key)"
   echo "LANGFUSE_BASE_URL=https://langfuse.example.com"
   ```

   没有 kubectl 时，在 Langfuse 项目打开 **Settings** → **API Keys**，创建一组新的密钥。

   其他密码也是模板生成的，放在 `langfuse-secrets`，队列的密码在 `langfuse-queue`，平时用不到。
5. 发送第一条追踪记录。设好这三个变量，运行 `pip install langfuse`，再运行这段程序：

   ```python
   from langfuse import get_client

   langfuse = get_client()
   with langfuse.start_as_current_observation(as_type="generation", name="hello", model="gpt-5") as generation:
       generation.update(input="Hello?", output="Hi there!", usage_details={"input": 5, "output": 3})
   langfuse.flush()
   ```

   几秒后就能在 **Tracing** 看到这条记录。

OpenAI SDK、LangChain、LiteLLM 等工具的接法见 [Langfuse 的集成列表](https://langfuse.com/integrations)。

## 配置

### 添加成员

访客不能自己注册。要让同事加入：

1. 在 Langfuse 打开组织的 **Settings** → **Members**，点击 **Add new member**，填入对方的邮箱。
2. 在 Zeabur 开源版打开 `langfuse` 的**变量**标签页，把 `AUTH_DISABLE_SIGNUP` 改成 `false`。服务重新就绪后，请对方打开 `https://<你的域名>/auth/sign-up`，用同一个邮箱注册。
3. 把 `AUTH_DISABLE_SIGNUP` 改回 `true`。

### 发送邮件

修改密码和发送邀请都需要邮件服务器。在 `langfuse` 和 `langfuse-worker` 都加上这些变量：

```dotenv
SMTP_CONNECTION_URL=smtp://user:password@smtp.example.com:587
EMAIL_FROM_ADDRESS=langfuse@example.com
```

### 更换域名

文件会从域名的 `/langfuse-files` 路径上传和下载。更换域名后，请在 `langfuse` 和 `langfuse-worker` 都修改变量 `DOMAIN`，并在新域名保留这个路径。

### 企业版功能

Langfuse 采用 MIT 许可，但 `ee` 目录有[自己的许可条款](https://github.com/langfuse/langfuse/blob/main/ee/LICENSE)。审计日志等功能需要许可密钥，详见 Langfuse 文档的 [Enterprise license key](https://langfuse.com/self-hosting/license-key)。

### 备份与恢复

- `langfuse-db`：用户、项目和提示词。
- 卷 `langfuse-clickhouse-data`（`/var/lib/clickhouse`）：链路追踪数据。
- 卷 `langfuse-s3-data`（`/data`）：以下两个存储桶。
- `langfuse-events`：`LANGFUSE_S3_EVENT_UPLOAD_BUCKET` 指定的事件存储桶。
- `langfuse-files`：`LANGFUSE_S3_MEDIA_UPLOAD_BUCKET` 和 `LANGFUSE_S3_BATCH_EXPORT_BUCKET` 共用的媒体和批量导出存储桶。
- Secret `langfuse-secrets`：解密模型服务商密钥需要 `encryption-key`，校验原有 API 密钥还需要 `salt`。
- Secret `langfuse-queue`：缺少 `password`，工作进程无法连接队列。

1. 暂停接收数据，停止 `langfuse`。
2. 等 `langfuse-worker` 处理完 `langfuse-dragonfly` 里的任务。空队列不用备份。
3. 停止 `langfuse-worker`。
4. 备份卷之前先停止 `langfuse-clickhouse` 和 `langfuse-s3`。
5. 等两处数据都恢复后再启动工作进程。

恢复后在原项目中查看一条追踪记录和关联的媒体文件。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### Langfuse 一直没有就绪

在 Zeabur 开源版打开 `langfuse` 服务，查看**日志**标签页。Langfuse 会先等数据库、ClickHouse、队列和文件存储启动，所以也要确认这些服务都已就绪。副本一直在等待时，打开**部署记录**，切换到**事件**。出现 `Insufficient memory` 说明服务器剩下的内存不到 2.3 GiB。出现 `OOMKilled` 时，到**设置** → **计算资源**调高**内存上限**。

不用 Zeabur 开源版时，用 `kubectl -n <namespace> logs deployment/langfuse --all-containers` 查看日志。

### 看不到追踪记录

先检查密钥和地址。应用的日志出现 `401`，说明密钥不对。再看 `langfuse-worker` 的**日志**标签页，追踪记录由它写进 ClickHouse。运行时间很短的程序，结束前要调用 `langfuse.flush()`。
