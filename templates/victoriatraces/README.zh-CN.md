## 简介

[VictoriaTraces](https://docs.victoriametrics.com/victoriatraces/) 用来存放追踪。一条追踪会记录一个请求经过哪些应用，每一步花了多少时间。

这个模板为一个项目运行一个 VictoriaTraces，由 VictoriaMetrics operator 管理，追踪保留 14 天。应用用 OpenTelemetry 发送追踪，你在 Grafana 查看。每个请求都需要密码。它没有域名。

以下步骤都用 `victoriatraces` 这个名称。你在安装表单填了别的名称时，请换成那个名称。

## 开始使用

1. 在 Zeabur 开源版打开 `victoriatraces` 服务。**概览**显示副本已就绪，服务就启动好了。
2. 账号是 `admin`。要获取密码，打开**变量**，点击 `httpAuth_password` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `victoriatraces-auth` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret victoriatraces-auth -o jsonpath='{.data.password}' | base64 -d
   ```

3. 发送同一个项目里某个应用的追踪。这个应用要有 OpenTelemetry SDK 或 agent。先把 `<password>` 换成密码，运行这行得到密钥：

   ```sh
   printf 'admin:%s' '<password>' | base64
   ```

   然后打开应用的**变量**，加上这些变量。`my-app` 换成应用的名称，`<key>` 换成刚才的密钥：

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_TRACES_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://victoriatraces:10428/insert/opentelemetry/v1/traces
   OTEL_EXPORTER_OTLP_TRACES_HEADERS=Authorization=Basic%20<key>
   ```

   这些变量只影响追踪，日志和指标可以发到别的地方。
4. 使用一次应用，再确认追踪已经送到。请用 kubectl 转发端口，Zeabur 开源版没有转发端口的界面：

   ```sh
   kubectl -n <namespace> port-forward service/victoriatraces 10428
   ```

   然后打开 `http://localhost:10428/select/vmui/`，用 `admin` 登录，查询 `{resource_attr:service.name="my-app"}`。几秒后会列出应用的 span，也就是追踪里的每一步。
5. 在 Grafana 查看追踪。在同一个项目安装 `grafana` 模板，**VictoriaTraces 数据源**填 `victoriatraces`。表单不会问密码，Grafana 会自己从机密变量读取。已经装好 Grafana 的话，在 Grafana 打开 **Connections** → **Data sources**，添加 **Jaeger**，网址填 `http://victoriatraces:10428/select/jaeger`，验证方式选 **Basic authentication**，再填 `admin` 和密码。然后打开 **Explore**，在 **Service Name** 选你的应用。

## 配置

### 只能用 gRPC 的应用

VictoriaTraces 在这里只用 HTTP 接收追踪。它的 gRPC 端口不能要求密码，所以没有开启。请把应用的协议改成 `http/protobuf`，或在中间放一个 OpenTelemetry Collector。详见 VictoriaTraces 文档的 [Data ingestion](https://docs.victoriametrics.com/victoriatraces/data-ingestion/)。

### 保留更久，或调高内存

Deployment 由 operator 管理，所以要改 VTSingle。打开项目的**对象**页面，打开 VTSingle `victoriatraces`，切换到 YAML 视图，点击**编辑**。修改 `retentionPeriod`，或 `resources` 下面的 `memory`，检查后应用。服务会重启，这段时间收不到新追踪。详见 VictoriaTraces 文档的 [Retention](https://docs.victoriametrics.com/victoriatraces/#retention)。

### 删除后会留下什么

删除 VTSingle `victoriatraces` 后，卷 `victoriatraces` 会留在项目里。不再需要这些追踪时，到**对象**页面删除这个 PersistentVolumeClaim。

### 备份与恢复

- `victoriatraces`：追踪数据保存在 operator 管理的卷上。挂载路径请查看生成的 Deployment。
- Secret `victoriatraces-auth`：没有 `password`，客户端无法写入或查询。

先暂停数据上报。请管理员通过 operator 让服务在复制卷期间保持停止，避免索引不完整。

恢复后先检查一个已有 ID 的追踪记录，再恢复写入。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 请求返回 401

没有带账号密码，或账号密码有错。账号是 `admin`。密码请对照机密变量 `victoriatraces-auth` 的 `password`，也看看结尾有没有多出空格或换行。用 `<key>` 连接时，请重新生成一次。

### 收不到应用的追踪

在应用的日志里找和 `victoriatraces` 有关的错误。确认应用在同一个项目里，协议是 `http/protobuf`，而且网址以 `/insert/opentelemetry/v1/traces` 结尾。

### 服务因为 OOMKilled 重启

打开 `victoriatraces` 服务的**部署记录**，切换到**事件**。`OOMKilled` 说明内存不够。请按“配置”调高 `memory`，或让应用少发一些追踪，例如用 `OTEL_TRACES_SAMPLER=parentbased_traceidratio` 和 `OTEL_TRACES_SAMPLER_ARG=0.1` 每十条发一条。
