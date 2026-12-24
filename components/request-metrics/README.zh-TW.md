## 簡介

請求指標記錄每個 Service 收到多少請求、失敗多少、花了多久。每分鐘從 VictoriaLogs 讀一次 Traefik 的存取日誌，把統計結果寫進 VictoriaMetrics。

想看請求數、錯誤率和回應時間，又不想改應用程式時，就裝它。需要從 Zeabur Catalog 安裝的 Traefik、VictoriaLogs 和 VictoriaMetrics。

統計的是經過 Traefik（網域或位址）送到 Service 的請求，不包含：

- 叢集內 Service 之間的流量，以及 TCP 和 UDP 路由。
- 不符合任何路由的請求，也就是 Traefik 回應 404 的那些。
- K3s 或 RKE2 裝在 `kube-system` 的 Traefik。VictoriaLogs 不收那裡的日誌。

序列只有 Namespace、Service 和狀態碼類別，沒有訪客位址、路徑或網域。Service 沒有運作中的副本時，請求仍會計入，類別是 `5xx`。

## 使用方式

每一分鐘結束後，兩分鐘內就能在 VictoriaMetrics 查到。

| 序列 | 值 | 標籤 |
| --- | --- | --- |
| `service_requests` | 一分鐘內的請求數 | `namespace`、`service`、`code`（例如 `2xx`、`5xx`） |
| `service_request_duration_seconds_bucket` | 一分鐘內的請求數，依花費時間分組 | 同上，再加 `vmrange` |
| `service_requests_counted` | 有統計的每一分鐘都是 `1` | `namespace` |

每個值是那一分鐘的總數，不是累計值，所以要用 `sum_over_time` 把各分鐘加起來。先轉發 VictoriaMetrics 的連接埠再查詢：

```sh
kubectl -n observability port-forward svc/vmsingle-vm-victoria-metrics-k8s-stack 8428:8428
```

過去一小時各 Service 的請求數：

```sh
curl localhost:8428/api/v1/query --data-urlencode 'query=sum by (namespace, service) (sum_over_time(service_requests[1h]))'
```

`shop` 裡回應 5xx 的請求比例：

```sh
curl localhost:8428/api/v1/query --data-urlencode 'query=(sum(sum_over_time(service_requests{namespace="shop", code="5xx"}[1h])) default 0) / sum(sum_over_time(service_requests{namespace="shop"}[1h]))'
```

`shop` 裡 95% 的請求在幾秒內完成：

```sh
curl localhost:8428/api/v1/query --data-urlencode 'query=histogram_quantile(0.95, sum by (vmrange) (sum_over_time(service_request_duration_seconds_bucket{namespace="shop"}[1h])))'
```

WebSocket 連線在關閉時算一個請求，`code` 是 `0`，花費時間是連線開著的時間。加上 `code!="0"` 就能排除。

每一分鐘只統計一次，時間是那一分鐘結束後的 30 到 90 秒。更晚才送到 VictoriaLogs 的日誌不會計入。統計時讀不到 VictoriaLogs（例如它正在重新啟動），那一分鐘就沒有資料。

沒有請求的那一分鐘，`service_requests` 也沒有資料。要分辨是沒有請求還是沒有統計，請看 `service_requests_counted`：每個 Namespace 都有這個序列，沒有請求時也有，每一分鐘結束後三分鐘內會出現。如果超過五分鐘沒有新的值，就是統計停了。

## 移除

移除會刪除規則和執行規則的 vmalert。已經存下的序列到了 VictoriaMetrics 的保留期限才會刪除。Traefik、VictoriaLogs 和 VictoriaMetrics 會留著。詳見[移除元件](https://oss.zeabur.com/zh-TW/docs/zeabur/cluster/components/#移除元件)。

## 疑難排解

### 查不到任何序列

先打開某個 Service 的網站，再確認存取日誌有寫出 Service。如果沒有印出東西，表示 Traefik 是從舊版目錄安裝的，請更新：

```sh
kubectl -n traefik logs -l app.kubernetes.io/name=traefik --tail=200 | grep KubernetesServiceName
```

再看 vmalert 的日誌有沒有錯誤。出現 `connection refused` 或逾時，可能是 NetworkPolicy 擋住它連到 VictoriaLogs。請讓 `observability` 裡標籤為 `app.kubernetes.io/name: vmalert` 的 Pod 連到連接埠 9428：

```sh
kubectl -n observability logs deploy/vmalert-request-metrics -c vmalert --tail=20
```
