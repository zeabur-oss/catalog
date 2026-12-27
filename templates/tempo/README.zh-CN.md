## 简介

[Tempo](https://grafana.com/docs/tempo/latest/introduction/) 用来存放追踪（trace）。一条追踪会记录一个请求经过哪些应用，以及每一步花了多久。

这个模板为一个项目运行一个 Tempo，附带一个卷，追踪保留 14 天。应用用 OpenTelemetry 把追踪发过来，你在 Grafana 里看。Tempo 没有网页，没有登录机制，也没有域名，只有同一个项目里的应用能访问。

## 开始使用

1. 在 Zeabur 开源版打开 `tempo` 服务。**概览**显示副本已就绪，服务就启动好了。它没有密码。
2. 让同一个项目里的应用发送追踪。应用要先装好 OpenTelemetry SDK 或代理程序。把下面这些变量添加到应用的**变量**，并把 `my-app` 换成应用的名称：

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_TRACES_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://tempo:4318/v1/traces
   ```

   这些变量只影响追踪，日志和指标可以发到别的地方。
3. 用一次应用，再确认追踪已经送到。用 kubectl 转发端口，Zeabur 开源版没有转发端口的界面：

   ```sh
   kubectl -n <namespace> port-forward service/tempo 3200
   ```

   在另一个终端列出最近的追踪：

   ```sh
   curl http://localhost:3200/api/search
   ```

   结果的 `rootServiceName` 会是你的应用。新的追踪可能要等半分钟才会出现。这里只列出最近几分钟的追踪。
4. 在 Grafana 看追踪。在同一个项目安装 `grafana` 模板，**Tempo 数据源**填 `tempo`。已经装好 Grafana 的话，在 Grafana 打开 **Connections** → **Data sources**，添加 **Tempo**，网址填 `http://tempo:3200`，不用设置验证。然后打开 **Explore**，选 **Search**，在 **Service Name** 选你的应用。

## 配置

### 用 gRPC 发送追踪

有些应用和采集工具用 gRPC 发送 OTLP。请改用端口 `4317`，不要加路径：

```sh
OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=grpc
OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://tempo:4317
```

这个模板只接受 OTLP。应用发的是 Zipkin 或 Jaeger 格式时，中间要加一个 OpenTelemetry Collector。详见 Tempo 文档的 [Instrument for distributed tracing](https://grafana.com/docs/tempo/latest/set-up-for-tracing/instrument-send/)。

### 保留更久

打开 `tempo` 服务的**变量**，修改 `TEMPO_RETENTION`，例如改成 `30d`。服务会重启。空间不够时，请扩大卷 `tempo-data`。

### 修改其他配置

配置文件在 ConfigMap `tempo-config` 里，Tempo 只在启动时读取。打开项目的**对象**页面，打开这个 ConfigMap，切换到 YAML 视图，点击**编辑**修改，检查后应用。再点击 `tempo` 服务页面顶部的**重启**。详见 Tempo 文档的 [Configuration](https://grafana.com/docs/tempo/latest/configuration/)。

### 备份与恢复

- 卷 `tempo-data`（`/var/tempo`）：追踪数据块和预写日志。

先暂停上报追踪数据，再停止 `tempo`。

恢复后按已有追踪 ID 查询，核对各个 span。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 收不到应用的追踪

看应用的日志，找和 `tempo` 有关的错误。端口 `4318` 要搭配 `http/protobuf` 和路径 `/v1/traces`；端口 `4317` 要搭配 `grpc`，不加路径。也要确认应用在同一个项目里。从其他项目或公开域名连接会超时。这是有意的，因为 Tempo 没有登录机制。

### 服务因为 OOMKilled 重启

打开 `tempo` 服务的**部署记录**，切换到**事件**。`OOMKilled` 说明内存不够。到**设置** → **计算资源**调高**内存上限**，或让应用少发一点追踪。例如设置 `OTEL_TRACES_SAMPLER=parentbased_traceidratio` 和 `OTEL_TRACES_SAMPLER_ARG=0.1`，每十条只发一条。
