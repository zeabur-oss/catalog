## 简介

请求指标记录每个 Service 收到多少请求、失败多少、花了多久。每分钟从 VictoriaLogs 读一次 Traefik 的访问日志，把统计结果写入 VictoriaMetrics。

想看请求数、错误率和响应时间，又不想改应用时，就安装它。需要从 Zeabur Catalog 安装的 Traefik、VictoriaLogs 和 VictoriaMetrics。

统计的是经过 Traefik（域名或地址）到达 Service 的请求，不包含：

- 集群内 Service 之间的流量，以及 TCP 和 UDP 路由。
- 不匹配任何路由的请求，也就是 Traefik 响应 404 的那些。
- K3s 或 RKE2 装在 `kube-system` 的 Traefik。VictoriaLogs 不收集那里的日志。

时间序列只有 Namespace、Service 和状态码类别，没有访客地址、路径或域名。Service 没有运行中的副本时，请求仍会计入，类别是 `5xx`。

## 使用方法

每一分钟结束后，两分钟内就能在 VictoriaMetrics 查到。

| 时间序列 | 值 | 标签 |
| --- | --- | --- |
| `service_requests` | 一分钟内的请求数 | `namespace`、`service`、`code`（例如 `2xx`、`5xx`） |
| `service_request_duration_seconds_bucket` | 一分钟内的请求数，按耗时分组 | 同上，再加 `vmrange` |
| `service_requests_counted` | 有统计的每一分钟都是 `1` | `namespace` |

每个值是那一分钟的总数，不是累计值，所以要用 `sum_over_time` 把各分钟加起来。先转发 VictoriaMetrics 的端口再查询：

```sh
kubectl -n observability port-forward svc/vmsingle-vm-victoria-metrics-k8s-stack 8428:8428
```

过去一小时各 Service 的请求数：

```sh
curl localhost:8428/api/v1/query --data-urlencode 'query=sum by (namespace, service) (sum_over_time(service_requests[1h]))'
```

`shop` 里响应 5xx 的请求比例：

```sh
curl localhost:8428/api/v1/query --data-urlencode 'query=(sum(sum_over_time(service_requests{namespace="shop", code="5xx"}[1h])) default 0) / sum(sum_over_time(service_requests{namespace="shop"}[1h]))'
```

`shop` 里 95% 的请求在几秒内完成：

```sh
curl localhost:8428/api/v1/query --data-urlencode 'query=histogram_quantile(0.95, sum by (vmrange) (sum_over_time(service_request_duration_seconds_bucket{namespace="shop"}[1h])))'
```

WebSocket 连接在关闭时算一个请求，`code` 是 `0`，耗时是连接打开的时间。加上 `code!="0"` 就能排除。

每一分钟只统计一次，时间是那一分钟结束后的 30 到 90 秒。更晚才送到 VictoriaLogs 的日志不会计入。统计时读不到 VictoriaLogs（例如它正在重启），那一分钟就没有数据。

没有请求的那一分钟，`service_requests` 也没有数据。要分辨是没有请求还是没有统计，请看 `service_requests_counted`：每个 Namespace 都有这个时间序列，没有请求时也有，每一分钟结束后三分钟内会出现。如果超过五分钟没有新的值，就是统计停了。

## 移除

移除会删除规则和运行规则的 vmalert。已经存下的时间序列到了 VictoriaMetrics 的保留期限才会删除。Traefik、VictoriaLogs 和 VictoriaMetrics 会留下。详见[移除组件](https://oss.zeabur.com/zh-CN/docs/zeabur/cluster/components/#移除组件)。

## 故障排除

### 查不到任何时间序列

先打开某个 Service 的网站，再确认访问日志写出了 Service。如果没有输出，表示 Traefik 是从旧版目录安装的，请更新：

```sh
kubectl -n traefik logs -l app.kubernetes.io/name=traefik --tail=200 | grep KubernetesServiceName
```

再看 vmalert 的日志有没有错误。出现 `connection refused` 或超时，可能是 NetworkPolicy 挡住它连接 VictoriaLogs。请让 `observability` 里标签为 `app.kubernetes.io/name: vmalert` 的 Pod 连接端口 9428：

```sh
kubectl -n observability logs deploy/vmalert-request-metrics -c vmalert --tail=20
```
