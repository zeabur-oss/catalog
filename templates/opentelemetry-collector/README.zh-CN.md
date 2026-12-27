## 简介

[OpenTelemetry Collector](https://opentelemetry.io/docs/collector/) 让项目里的应用把追踪、指标和日志都发送到同一个地址，再由它转发到你选的服务。应用不需要知道这些服务的地址和密码。

这个模板运行 Collector 的 contrib 版本，可以搭配 VictoriaMetrics、VictoriaLogs、VictoriaTraces、Loki 和 Tempo 模板，在安装表单填入它们的服务名称就能连接。都没填时，Collector 只会在日志里记下收到多少数据。

## 开始使用

1. 在 Zeabur 开源版打开 `opentelemetry-collector` 服务。**概览**显示副本已就绪，就可以使用了。
2. 从同一个项目的应用发送数据。应用要有 OpenTelemetry SDK 或代理程序。在应用的**变量**加入这些设置，把 `my-app` 换成应用的名称：

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_EXPORTER_OTLP_ENDPOINT=http://opentelemetry-collector:4318
   OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf
   OTEL_TRACES_EXPORTER=otlp
   OTEL_METRICS_EXPORTER=otlp
   OTEL_LOGS_EXPORTER=otlp
   ```

   不需要的数据，就把那一项设为 `none`。要用 gRPC 时，端口改成 `4317`，协议改成 `grpc`。
3. 使用一次应用，再打开 `opentelemetry-collector` 服务的**日志**标签页。`Traces`、`Metrics`、`Logs` 开头的内容会显示收到多少数据。
4. 到存放数据的服务查看，例如用 Grafana。`grafana` 模板的安装表单也能连接同样的服务。

## 配置

### 添加或修改目的地

连接配置在 ConfigMap `opentelemetry-collector-config`，每个服务一个文件。打开项目的**对象**页面，打开这个 ConfigMap，切换到 YAML 视图，点击**编辑**。例如，这样会把追踪发送到 `tempo` 服务：

```yaml
  tempo.yaml: |
    exporters:
      otlp_http/tempo:
        endpoint: http://tempo:4318
        sending_queue: {batch: {}}
    service:
      pipelines:
        traces/tempo: {receivers: [otlp], processors: [memory_limiter], exporters: [otlp_http/tempo]}
```

要移除某个服务，就把它的文件改成 `"{}"`。检查后应用，再点击服务页上方的**重启**。

### 发送到其他服务

在同一个 ConfigMap 的 `custom.yaml` 放入其他 [exporter](https://opentelemetry.io/docs/collector/components/exporter/)，并像上面的例子一样给它自己的 pipeline。密钥不要写在 ConfigMap 里：加到**变量**，再在文件里写 `${env:MY_KEY}`。

### 指标与 Prometheus

`prometheus` 模板会自己向应用收集指标，不接收 Collector 发来的数据。要让指标经过 Collector，请用 `victoriametrics` 模板。

## 故障排除

### 应用连不到 Collector

确认应用在同一个项目。从其他项目或公开域名连接会超时，这是有意的，因为 Collector 没有登录机制。端口 `4318` 要用 `http/protobuf`，`4317` 要用 `grpc`。

### Collector 无法启动

在安装表单里填了 VictoriaMetrics、VictoriaLogs 或 VictoriaTraces 的服务名称后，Collector 要等拿到密码才能启动。如果 Pod 显示 `CreateContainerConfigError`，打开**部署记录**，切换到**事件**。这里会列出缺少的机密变量，或提示其中缺少 `password`。比如服务名填的是 `logs`，就要在同一个项目里有名为 `logs-auth` 的机密变量。机密变量里有了 `password`，Collector 就会自动启动。

### Collector 收到数据，但目的地没有

打开**日志**标签页，找 `Exporting failed`，那一行会写出是哪个服务。错误里有 `lookup` 表示服务名称不对。

### 服务因 OOMKilled 重启

打开**部署记录**，切到**事件**。`OOMKilled` 表示 Collector 的内存不够，到**设置** → **计算资源**调高**内存上限**。

详见 Zeabur 开源版文档的[查看日志、事件与用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
