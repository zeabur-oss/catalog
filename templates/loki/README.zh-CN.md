## 简介

[Loki](https://grafana.com/docs/loki/latest/get-started/overview/) 用来存放和搜索日志。它把很多应用的日志集中在一起，应用重启后，旧的日志也还在。

这个模板为一个项目运行一个 Loki，附带一个卷，日志保留 30 天。应用把日志发过来，你在 Grafana 里看。Loki 没有网页，没有登录机制，也没有域名，只有同一个项目里的应用能访问。

Loki 不会自己去收集应用打印出来的内容。应用要主动发送日志，例如用 OpenTelemetry。

## 开始使用

1. 在 Zeabur 开源版打开 `loki` 服务。**概览**显示副本已就绪，服务就启动好了，大约需要半分钟。它没有密码。
2. 让同一个项目里的应用发送日志。使用 OpenTelemetry SDK 的应用，需要下面这些变量。请添加到应用的**变量**，并把 `my-app` 换成应用的名称：

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_LOGS_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_LOGS_ENDPOINT=http://loki:3100/otlp/v1/logs
   ```

   这些变量只影响日志，追踪和指标可以发到别的地方。
3. 确认日志已经送到。用 kubectl 转发端口，Zeabur 开源版没有转发端口的界面：

   ```sh
   kubectl -n <namespace> port-forward service/loki 3100
   ```

   在另一个终端列出发过日志的应用：

   ```sh
   curl http://localhost:3100/loki/api/v1/label/service_name/values
   ```

   结果会有你的应用，例如 `"data":["my-app"]`。
4. 在 Grafana 看日志。在同一个项目安装 `grafana` 模板，**Loki 数据源**填 `loki`。已经装好 Grafana 的话，在 Grafana 打开 **Connections** → **Data sources**，添加 **Loki**，网址填 `http://loki:3100`，不用设置验证。然后打开 **Explore**，输入这个查询：

   ```logql
   {service_name="my-app"}
   ```

## 配置

### 不用 OpenTelemetry 发送日志

支持 Loki 的日志库和采集工具，请填这个地址，不用账号：

```text
http://loki:3100/loki/api/v1/push
```

想先试一下，可以在项目里有 `curl` 的终端发送一行：

```sh
curl -H 'Content-Type: application/json' http://loki:3100/loki/api/v1/push \
  -d "{\"streams\":[{\"stream\":{\"app\":\"demo\"},\"values\":[[\"$(date +%s)000000000\",\"hello\"]]}]}"
```

之后用 `{app="demo"}` 就能查到。详见 Loki 文档的 [Send data to Loki](https://grafana.com/docs/loki/latest/send-data/)。

### 保留更久

打开 `loki` 服务的**变量**，修改 `LOKI_RETENTION`，例如改成 `60d`。服务会重启。空间不够时，请扩大卷 `loki-data`。详见 Loki 文档的 [Log retention](https://grafana.com/docs/loki/latest/operations/storage/retention/)。

### 修改其他配置

配置文件在 ConfigMap `loki-config` 里，Loki 只在启动时读取。打开项目的**对象**页面，打开这个 ConfigMap，切换到 YAML 视图，点击**编辑**修改，检查后应用。再点击 `loki` 服务页面顶部的**重启**。详见 Loki 文档的 [Loki configuration parameters](https://grafana.com/docs/loki/latest/configure/)。

### 备份与恢复

- 卷 `loki-data`（`/loki`）：日志数据块和索引。

先暂停日志推送，再停止 `loki`，避免运行中复制导致索引与日志块不一致。

恢复后按原标签和时间范围查询，核对一条历史日志。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 收不到应用的日志

先看应用自己的日志，找和 `loki` 有关的错误。确认它在同一个项目里，端口是 `3100`。从其他项目或公开域名连接会超时。这是有意的，因为 Loki 没有登录机制。

### Loki 用状态码 400 拒绝日志

响应里有原因。`timestamp too old` 或 `entry too far behind` 说明应用发送了很旧的日志，或它的时钟不准。

### 服务因为 OOMKilled 重启

打开 `loki` 服务的**部署记录**，切换到**事件**。`OOMKilled` 说明内存不够，常见原因是查询的时间范围很长。到**设置** → **计算资源**调高**内存上限**，或缩短查询范围。
