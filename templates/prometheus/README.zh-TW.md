## 簡介

[Prometheus](https://prometheus.io/docs/introduction/overview/) 用來收集指標，也就是應用程式一段時間內的各種數字。它會去讀每個應用程式的指標頁面（通常是 `/metrics`），再讓你查詢。

這個範本為一個專案跑一個 Prometheus。你在 ConfigMap 列出應用程式，它每 30 秒去收集一次，資料保留 30 天。它沒有登入機制，也沒有網域，只有同一個專案裡的應用程式連得到。它和 Zeabur 開源版替整個叢集保存的指標是分開的。

Prometheus 只會主動收集。想讓應用程式把指標送過來，請用 `victoriametrics` 範本。

## 開始使用

1. 在 Zeabur 開源版打開 `prometheus` 服務。**概覽**顯示副本已就緒，服務就啟動好了。它沒有密碼。
2. 要在自己的電腦打開它的網頁，請用 kubectl 轉發連接埠。Zeabur 開源版沒有轉發連接埠的介面：

   ```sh
   kubectl -n <namespace> port-forward service/prometheus 9090
   ```

   接著打開 `http://localhost:9090`，輸入 `up`，按 **Execute**。表格裡 Prometheus 自己的值會是 `1`。
3. 加入你的應用程式。打開專案的**物件**頁面，打開 ConfigMap `prometheus-config`，切換到 YAML 檢視，按**編輯**。刪掉範例前面的 `#`，填上應用程式的 Service 名稱，以及提供指標的連接埠：

   ```yaml
      - job_name: my-app
        static_configs:
          - targets: ["my-app:8080"]
   ```

   檢查後套用。Prometheus 大約三分鐘內會讀到新設定，不用重新啟動。之後 `http://localhost:9090/targets` 會列出你的應用程式，狀態是 **UP**。

## 設定

### 在 Grafana 顯示指標

在同一個專案安裝 `grafana` 範本，**Prometheus 資料來源**填 `prometheus`。專案裡已經有 Grafana 的話，新增 **Prometheus** 類型的資料來源，網址填 `http://prometheus:9090`，不用設定驗證。詳見 Prometheus 文件的 [Grafana support](https://prometheus.io/docs/visualization/grafana/)。

### 應用程式需要密碼，或指標在別的路徑

在 ConfigMap `prometheus-config` 的 job 加上 `metrics_path`、`basic_auth` 或 `authorization`。讀得到這個 ConfigMap 的人，也看得到你寫的密碼。Prometheus 不能存取 Kubernetes API，所以每個目標都要自己寫，使用 `kubernetes_sd_configs` 的 job 找不到任何目標。詳見 Prometheus 文件的 [scrape_config](https://prometheus.io/docs/prometheus/latest/configuration/configuration/#scrape_config)。

### 保留更久

修改 ConfigMap `prometheus-config` 裡 `retention` 底下的 `time`，不用重新啟動。指標用到磁碟區的 80% 時，Prometheus 也會刪掉最舊的資料。如果先遇到這個限制，請擴充磁碟區 `prometheus-data`。詳見 Prometheus 文件的 [Storage](https://prometheus.io/docs/prometheus/latest/storage/#operational-aspects)。

### 發送告警

Prometheus 要透過 Alertmanager 發送告警，這個範本沒有附。最簡單的做法是把 Prometheus 加到 Grafana，在 Grafana 建立告警規則。

### 備份與還原

- 磁碟區 `prometheus-data`（`/prometheus`）：時間序列區塊和預寫式日誌。
- `prometheus-config`：記錄抓取目標和設定的 ConfigMap。

先停掉 `prometheus` 再備份磁碟區，以免索引和樣本對不起來。

還原後核對抓取目標，查一筆備份前的樣本。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 加了應用程式，卻沒有出現

打開 `prometheus` 服務的**日誌**分頁，找 `Error reloading config`。那一行會寫出檔案哪裡有錯，常見的是縮排。Prometheus 會繼續使用上一份正確的設定。設定有錯時，重新啟動後就起不來，所以請先改好 ConfigMap。

### 目標的狀態是 DOWN

`http://localhost:9090/targets` 會顯示錯誤。`connection refused` 或 `no such host` 表示連接埠或 Service 名稱有錯。`404` 表示指標在別的路徑，請設定 `metrics_path`。

### 其他應用程式連不到 Prometheus

只有同一個專案裡的 Pod 能連到連接埠 `9090`。從其他專案或公開網域連線會逾時。這是刻意的，因為 Prometheus 沒有登入機制。

### 服務因為 OOMKilled 重新啟動

打開 `prometheus` 服務的**部署紀錄**，切到**事件**。`OOMKilled` 表示記憶體不夠。到**設定** → **運算資源**調高**記憶體上限**，或減少收集的指標。
