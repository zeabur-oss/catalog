## 简介

[VictoriaLogs](https://docs.victoriametrics.com/victorialogs/) 用来存放和搜索日志。它自带网页，可以在同一个地方查看多个应用的日志。

这个模板为一个项目运行一个 VictoriaLogs，由 VictoriaMetrics operator 管理，日志保留 30 天。它不会自动采集应用打印的内容，要由应用或日志采集工具发过来。每个请求都需要密码。它没有域名。

以下步骤都用 `victorialogs` 这个名称。你在安装表单填了别的名称时，请换成那个名称。

## 开始使用

1. 在 Zeabur 开源版打开 `victorialogs` 服务。**概览**显示副本已就绪，服务就启动好了。
2. 账号是 `admin`。要获取密码，打开**变量**，点击 `httpAuth_password` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `victorialogs-auth` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret victorialogs-auth -o jsonpath='{.data.password}' | base64 -d
   ```

3. 发送同一个项目里某个应用的日志。这个应用要有 OpenTelemetry SDK 或 agent。先把 `<password>` 换成密码，运行这行得到密钥：

   ```sh
   printf 'admin:%s' '<password>' | base64
   ```

   然后打开应用的**变量**，加上这些变量。`my-app` 换成应用的名称，`<key>` 换成刚才的密钥：

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_LOGS_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_LOGS_ENDPOINT=http://victorialogs:9428/insert/opentelemetry/v1/logs
   OTEL_EXPORTER_OTLP_LOGS_HEADERS=Authorization=Basic%20<key>
   ```

   这些变量只影响日志，追踪和指标可以发到别的地方。
4. 查看日志。请用 kubectl 转发端口，Zeabur 开源版没有转发端口的界面：

   ```sh
   kubectl -n <namespace> port-forward service/victorialogs 9428
   ```

   然后打开 `http://localhost:9428/select/vmui/`，用 `admin` 登录，查询 `*`，就能看到最近几分钟的所有日志。查询 `{service.name="my-app"}`，只会看到你的应用。

## 配置

### 用其他方式发送日志

同一个项目里的应用和采集工具，用 `http://victorialogs:9428` 连接，账号是 `admin`，再加上密码。

- Grafana Alloy、Promtail 等支持 Loki 的工具，用 basic auth 写到 `http://victorialogs:9428/insert/loki/api/v1/push`。
- 能发 HTTP 请求的程序，都可以发送一行一条的 JSON。想先试一下，可以在项目里有 `curl` 的终端运行这段，时间填 `0` 代表现在：

  ```sh
  curl -u 'admin:<password>' -H 'Content-Type: application/stream+json' \
    -d '{"app":"demo","message":"hello","time":"0"}' \
    'http://victorialogs:9428/insert/jsonline?_stream_fields=app&_msg_field=message&_time_field=time'
  ```

  然后查询 `{app="demo"}`，就能看到这一行。

Fluent Bit、Vector 等工具的配置，请见 VictoriaLogs 文档的 [Data ingestion](https://docs.victoriametrics.com/victorialogs/data-ingestion/)。

### 搜索日志

查询语法是 LogsQL。`error` 在所有日志里找这个词，`{app="demo"} error` 只找一个应用，`_time:1h error` 只找最近一小时。详见 VictoriaLogs 文档的 [LogsQL](https://docs.victoriametrics.com/victorialogs/logsql/)。

`grafana` 模板不能显示这些日志，因为 Grafana 要另外安装插件才行。想在 Grafana 看日志时，请改用 `loki` 模板。

### 保留更久，或调高内存

Deployment 由 operator 管理，所以要改 VLSingle。打开项目的**对象**页面，打开 VLSingle `victorialogs`，切换到 YAML 视图，点击**编辑**。修改 `retentionPeriod`，或 `resources` 下面的 `memory`，检查后应用。服务会重启，这段时间收不到新日志。详见 VictoriaLogs 文档的 [Retention](https://docs.victoriametrics.com/victorialogs/#retention)。

### 删除后会留下什么

删除 VLSingle `victorialogs` 后，卷 `victorialogs` 会留在项目里。不再需要这些日志时，到**对象**页面删除这个 PersistentVolumeClaim。

### 备份与恢复

- `victorialogs`：日志保存在 operator 管理的卷上。挂载路径请查看生成的 Deployment。
- Secret `victorialogs-auth`：没有 `password`，客户端无法写入或查询。

先暂停数据上报。请管理员通过 operator 让服务在复制卷期间保持停止，避免索引不完整。

恢复后先检查指定时间段内的一条日志，再恢复写入。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 请求返回 401

没有带账号密码，或账号密码有错。账号是 `admin`。密码请对照机密变量 `victorialogs-auth` 的 `password`，也看看结尾有没有多出空格或换行。用 `<key>` 连接时，请重新生成一次。

### 收不到应用的日志

在应用的日志里找和 `victorialogs` 有关的错误。确认应用在同一个项目里，而且网址以 `/insert/opentelemetry/v1/logs` 结尾。时间比保留期限更早，或比现在晚两天以上的日志，都会被丢弃。

### 服务因为 OOMKilled 重启

打开 `victorialogs` 服务的**部署记录**，切换到**事件**。`OOMKilled` 说明内存不够。请按“配置”调高 `memory`。
