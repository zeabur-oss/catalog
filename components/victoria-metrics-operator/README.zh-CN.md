## 简介

VictoriaMetrics operator 根据 `VMSingle`、`VLSingle` 这类自定义资源，创建并管理指标和日志的存储服务。它也能读取 Prometheus operator 的对象，所以现有的应用清单照样能用。

不用单独安装。VictoriaMetrics 和 VictoriaLogs 需要这个 operator，Zeabur 开源版会先装好。operator 需要 cert-manager（或其他提供 `certificates` 的组件），来签发 admission webhook 的证书。

operator 管理每个 Namespace 的对象，能读取所有 Secret、在任何 Namespace 创建 Pod，也能创建 ClusterRole 和绑定，所以令牌等于 cluster-admin。

## 使用方法

operator 没有 Zeabur 开源版界面。安装 VictoriaMetrics 或 VictoriaLogs 之后 operator 才开始工作。确认 operator 在运行，并列出它管理的对象：

```sh
kubectl -n observability get deploy victoria-metrics-operator
kubectl get vmsingle,vlsingle -A
```

要自己编写抓取目标、告警规则这类对象，详见 [operator 文档](https://docs.victoriametrics.com/operator/)。

## 移除

先移除 VictoriaMetrics 和 VictoriaLogs，想沿用的告警规则或通知渠道先自己备份。接着列出其他项目中还有哪些存储服务：

```sh
kubectl get vmsingle,vmcluster,vlsingle,vlcluster,vtsingle,vtcluster -A
```

移除 operator 前，清理 Job 会删除 `observability` Namespace 中由它管理的对象，包括存储服务、代理、告警规则、抓取对象、探测，以及存成 `VMAlertmanagerConfig` 的通知渠道。其他 Namespace 中的对象不会动。

如果其他命名空间还有存储服务，Catalog 会阻止移除。直接卸载 Helm chart 后，这些服务就没有控制器管理了，命名空间可能一直处于 `Terminating` 状态。重新安装 operator 即可继续处理删除请求。

CRD 会保留，清理 hook 的 ClusterRole 和 ClusterRoleBinding 也会保留。其他已安装的组件还需要它时，Zeabur 开源版会拒绝移除。详见[移除组件](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/components/#移除组件)。清理 Job 及其 ServiceAccount 的删除策略也是 `before-hook-creation`，卸载后请检查 `observability` 中是否还留有这两个对象。

## 故障排除

### 创建 VictoriaMetrics 对象时出现 webhook 错误

admission webhook 需要证书。确认证书已就绪，operator 的 Pod 也在运行：

```sh
kubectl -n observability get certificate victoria-metrics-operator-validation
kubectl -n observability get pods
```
