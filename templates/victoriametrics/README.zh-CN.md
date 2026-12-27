## 简介

[VictoriaMetrics](https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/) 用来存放指标，也就是应用在一段时间内的各种数字。它接收和 Prometheus 相同的数据与查询，通常占用更少的内存和磁盘空间。

这个模板为一个项目运行一个 VictoriaMetrics，由 VictoriaMetrics operator 管理。应用可以把指标发过来，它也能每分钟去应用收集一次。每个请求都需要密码。它没有域名，也和 Zeabur 开源版为整个集群保存的指标分开。

以下步骤都用 `victoriametrics` 这个名称。你在安装表单填了别的名称时，请换成那个名称。

## 开始使用

1. 在 Zeabur 开源版打开 `victoriametrics` 服务。**概览**显示副本已就绪，服务就启动好了。
2. 账号是 `admin`。要获取密码，打开**变量**，点击 `httpAuth_password` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `victoriametrics-auth` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret victoriametrics-auth -o jsonpath='{.data.password}' | base64 -d
   ```

3. 要在自己的电脑上打开它的网页，请用 kubectl 转发端口。Zeabur 开源版没有转发端口的界面：

   ```sh
   kubectl -n <namespace> port-forward service/victoriametrics 8428
   ```

   然后打开 `http://localhost:8428/vmui/`，用 `admin` 登录。查询填 `process_resident_memory_bytes`，点击 **Execute Query**。图表会画出 VictoriaMetrics 自己占用的内存，看得到就说明运行正常。
4. 收集应用的指标。应用如果有 Prometheus 格式的指标页面（通常是 `/metrics`），打开项目的**对象**页面，打开 ConfigMap `victoriametrics-scrape`，切换到 YAML 视图，点击**编辑**。删掉示例前面的 `#`，填上应用的 Service 名称和端口：

   ```yaml
   scrape_configs:
     - job_name: my-app
       static_configs:
         - targets: ["my-app:8080"]
   ```

   检查后应用。大约三分钟内就有数据，不用重启。之后查询 `up`，`my-app` 会是 `1`。看到 `0`，说明读不到那个页面。

其他写入和读取指标的方法，请见“配置”。

## 配置

### 从应用发送指标

同一个项目里的应用和采集工具，用 `http://victoriametrics:8428` 连接，账号是 `admin`，再加上密码。

- Prometheus、Grafana Alloy 等采集工具，用 `remote_write` 和 basic auth 写到 `http://victoriametrics:8428/api/v1/write`。
- 使用 OpenTelemetry SDK 的应用，需要这些环境变量：

  ```sh
  OTEL_METRICS_EXPORTER=otlp
  OTEL_EXPORTER_OTLP_METRICS_PROTOCOL=http/protobuf
  OTEL_EXPORTER_OTLP_METRICS_ENDPOINT=http://victoriametrics:8428/opentelemetry/v1/metrics
  OTEL_EXPORTER_OTLP_METRICS_HEADERS=Authorization=Basic%20<key>
  ```

  把 `<password>` 换成密码后运行这行，就会得到 `<key>`：

  ```sh
  printf 'admin:%s' '<password>' | base64
  ```

想先试一下，可以在项目里有 `curl` 的终端发送一个数值：

```sh
curl -u 'admin:<password>' -d 'orders_total{shop="demo"} 42' http://victoriametrics:8428/api/v1/import/prometheus
```

大约 30 秒后，查询 `orders_total` 就能看到。详见 VictoriaMetrics 文档的 [Data ingestion](https://docs.victoriametrics.com/victoriametrics/data-ingestion/) 和 [OpenTelemetry](https://docs.victoriametrics.com/victoriametrics/integrations/opentelemetry/)。

### 在 Grafana 显示指标

在同一个项目安装 `grafana` 模板，**VictoriaMetrics 数据源**填 `victoriametrics`。表单不会问密码，Grafana 会自己从机密变量读取。项目里已经有 Grafana 的话，添加 **Prometheus** 类型的数据源，网址填 `http://victoriametrics:8428`，验证方式选 **Basic authentication**，再填 `admin` 和密码。详见 VictoriaMetrics 文档的 [Grafana](https://docs.victoriametrics.com/victoriametrics/integrations/grafana/)。

### 收集需要密码的应用

在 ConfigMap `victoriametrics-scrape` 的 job 加上 `basic_auth` 或 `authorization`。能读取这个 ConfigMap 的人，也能看到你写的密码。VictoriaMetrics 不能访问 Kubernetes API，所以每个目标都要自己写，使用 `kubernetes_sd_configs` 的 job 找不到任何目标。详见 VictoriaMetrics 文档的 [How to scrape Prometheus exporters](https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/#how-to-scrape-prometheus-exporters-such-as-node-exporter)。

### 保留更久，或调高内存

Deployment 由 operator 管理，所以要改 VMSingle。打开项目的**对象**页面，打开 VMSingle `victoriametrics`，切换到 YAML 视图，点击**编辑**。修改 `retentionPeriod`，或 `resources` 下面的 `memory`，检查后应用。服务会重启，这段时间收不到新指标。详见 VictoriaMetrics 文档的 [Retention](https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/#retention)。

### 删除后会留下什么

删除 VMSingle `victoriametrics` 后，卷 `victoriametrics` 会留在项目里。不再需要这些指标时，到**对象**页面删除这个 PersistentVolumeClaim。

### 备份与恢复

- `victoriametrics`：时序数据保存在 operator 管理的卷上。挂载路径请查看生成的 Deployment。
- `victoriametrics-scrape`：保存采集目标的 ConfigMap。
- Secret `victoriametrics-auth`：没有 `password`，客户端无法写入或查询。

先暂停数据上报。请管理员通过 operator 让服务在复制卷期间保持停止，避免索引不完整。

恢复后先检查一条历史样本和采集目标，再恢复写入。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 请求返回 401

没有带账号密码，或账号密码有错。账号是 `admin`。密码请对照机密变量 `victoriametrics-auth` 的 `password`，也看看结尾有没有多出空格或换行。

### 加了目标，却看不到应用

按“开始使用”转发端口，再打开 `http://localhost:8428/targets`。页面会列出每个目标和最近一次的错误。`connection refused` 或 `no such host` 说明端口或 Service 名称有错。页面上没有那个目标时，打开 `victoriametrics` 服务的**日志**标签页，找和 `scrape.yaml` 有关的错误。配置有错时，会继续使用上一份正确的配置。

### 服务因为 OOMKilled 重启

打开 `victoriametrics` 服务的**部署记录**，切换到**事件**。`OOMKilled` 说明内存不够。请按“配置”调高 `memory`。
