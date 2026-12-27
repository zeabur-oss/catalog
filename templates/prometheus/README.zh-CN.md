## 简介

[Prometheus](https://prometheus.io/docs/introduction/overview/) 用来收集指标，也就是应用在一段时间内的各种数字。它会去读取每个应用的指标页面（通常是 `/metrics`），再供你查询。

这个模板为一个项目运行一个 Prometheus。你在 ConfigMap 里列出应用，它每 30 秒去收集一次，数据保留 30 天。它没有登录机制，也没有域名，只有同一个项目里的应用能访问。它和 Zeabur 开源版为整个集群保存的指标是分开的。

Prometheus 只会主动收集。想让应用把指标发过来，请用 `victoriametrics` 模板。

## 开始使用

1. 在 Zeabur 开源版打开 `prometheus` 服务。**概览**显示副本已就绪，服务就启动好了。它没有密码。
2. 要在自己的电脑上打开它的网页，请用 kubectl 转发端口。Zeabur 开源版没有转发端口的界面：

   ```sh
   kubectl -n <namespace> port-forward service/prometheus 9090
   ```

   然后打开 `http://localhost:9090`，输入 `up`，点击 **Execute**。表格里 Prometheus 自己的值会是 `1`。
3. 加入你的应用。打开项目的**对象**页面，打开 ConfigMap `prometheus-config`，切换到 YAML 视图，点击**编辑**。删掉示例前面的 `#`，填上应用的 Service 名称，以及提供指标的端口：

   ```yaml
      - job_name: my-app
        static_configs:
          - targets: ["my-app:8080"]
   ```

   检查后应用。Prometheus 大约三分钟内会读到新配置，不用重启。之后 `http://localhost:9090/targets` 会列出你的应用，状态是 **UP**。

## 配置

### 在 Grafana 显示指标

在同一个项目安装 `grafana` 模板，**Prometheus 数据源**填 `prometheus`。项目里已经有 Grafana 的话，添加 **Prometheus** 类型的数据源，网址填 `http://prometheus:9090`，不用设置验证。详见 Prometheus 文档的 [Grafana support](https://prometheus.io/docs/visualization/grafana/)。

### 应用需要密码，或指标在别的路径

在 ConfigMap `prometheus-config` 的 job 加上 `metrics_path`、`basic_auth` 或 `authorization`。能读取这个 ConfigMap 的人，也能看到你写的密码。Prometheus 不能访问 Kubernetes API，所以每个目标都要自己写，使用 `kubernetes_sd_configs` 的 job 找不到任何目标。详见 Prometheus 文档的 [scrape_config](https://prometheus.io/docs/prometheus/latest/configuration/configuration/#scrape_config)。

### 保留更久

修改 ConfigMap `prometheus-config` 里 `retention` 下面的 `time`，不用重启。指标占到卷的 80% 时，Prometheus 也会删掉最旧的数据。如果先遇到这个限制，请扩大卷 `prometheus-data`。详见 Prometheus 文档的 [Storage](https://prometheus.io/docs/prometheus/latest/storage/#operational-aspects)。

### 发送告警

Prometheus 要通过 Alertmanager 发送告警，这个模板没有附带。最简单的做法是把 Prometheus 加到 Grafana，在 Grafana 创建告警规则。

### 备份与恢复

- 卷 `prometheus-data`（`/prometheus`）：时序数据块和预写日志。
- `prometheus-config`：保存采集目标和配置的 ConfigMap。

先停止 `prometheus` 再复制卷，避免索引和样本不一致。

恢复后查看采集目标，查询备份前的一条样本。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 加了应用，却没有出现

打开 `prometheus` 服务的**日志**标签页，找 `Error reloading config`。那一行会写出文件哪里有错，常见的是缩进。Prometheus 会继续使用上一份正确的配置。配置有错时，重启后就启动不了，所以请先改好 ConfigMap。

### 目标的状态是 DOWN

`http://localhost:9090/targets` 会显示错误。`connection refused` 或 `no such host` 说明端口或 Service 名称有错。`404` 说明指标在别的路径，请设置 `metrics_path`。

### 其他应用连不到 Prometheus

只有同一个项目里的 Pod 能连到端口 `9090`。从其他项目或公开域名连接会超时。这是有意的，因为 Prometheus 没有登录机制。

### 服务因为 OOMKilled 重启

打开 `prometheus` 服务的**部署记录**，切换到**事件**。`OOMKilled` 说明内存不够。到**设置** → **计算资源**调高**内存上限**，或减少收集的指标。
