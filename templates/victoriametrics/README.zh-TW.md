## 簡介

[VictoriaMetrics](https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/) 用來存放指標，也就是應用程式一段時間內的各種數字。它接受和 Prometheus 相同的資料與查詢，通常用較少的記憶體和磁碟空間。

這個範本為一個專案跑一個 VictoriaMetrics，由 VictoriaMetrics operator 管理。應用程式可以把指標送過來，它也能每分鐘去應用程式收集一次。每個請求都需要密碼。它沒有網域，也和 Zeabur 開源版替整個叢集保存的指標分開。

以下步驟都用 `victoriametrics` 這個名稱。你在安裝表單填了別的名稱時，請換成那個名稱。

## 開始使用

1. 在 Zeabur 開源版打開 `victoriametrics` 服務。**概覽**顯示副本已就緒，服務就啟動好了。
2. 帳號是 `admin`。要取得密碼，打開**變數**，按 `httpAuth_password` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `victoriametrics-auth` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret victoriametrics-auth -o jsonpath='{.data.password}' | base64 -d
   ```

3. 要在自己的電腦打開它的網頁，請用 kubectl 轉發連接埠。Zeabur 開源版沒有轉發連接埠的介面：

   ```sh
   kubectl -n <namespace> port-forward service/victoriametrics 8428
   ```

   接著打開 `http://localhost:8428/vmui/`，用 `admin` 登入。查詢填 `process_resident_memory_bytes`，按 **Execute Query**。圖表會畫出 VictoriaMetrics 自己用掉的記憶體，看得到就表示運作正常。
4. 收集應用程式的指標。應用程式如果有 Prometheus 格式的指標頁面（通常是 `/metrics`），打開專案的**物件**頁面，打開 ConfigMap `victoriametrics-scrape`，切換到 YAML 檢視，按**編輯**。刪掉範例前面的 `#`，填上應用程式的 Service 名稱和連接埠：

   ```yaml
   scrape_configs:
     - job_name: my-app
       static_configs:
         - targets: ["my-app:8080"]
   ```

   檢查後套用。大約三分鐘內就有資料，不用重新啟動。之後查詢 `up`，`my-app` 會是 `1`。看到 `0`，表示讀不到那個頁面。

其他送入和讀取指標的方法，請見「設定」。

## 設定

### 從應用程式送出指標

同一個專案裡的應用程式和收集工具，用 `http://victoriametrics:8428` 連線，帳號是 `admin`，再加上密碼。

- Prometheus、Grafana Alloy 等收集工具，用 `remote_write` 和 basic auth 寫到 `http://victoriametrics:8428/api/v1/write`。
- 使用 OpenTelemetry SDK 的應用程式，需要這些環境變數：

  ```sh
  OTEL_METRICS_EXPORTER=otlp
  OTEL_EXPORTER_OTLP_METRICS_PROTOCOL=http/protobuf
  OTEL_EXPORTER_OTLP_METRICS_ENDPOINT=http://victoriametrics:8428/opentelemetry/v1/metrics
  OTEL_EXPORTER_OTLP_METRICS_HEADERS=Authorization=Basic%20<key>
  ```

  把 `<password>` 換成密碼後執行這行，就會得到 `<key>`：

  ```sh
  printf 'admin:%s' '<password>' | base64
  ```

想先試試看，可以在專案裡有 `curl` 的終端機送出一個數值：

```sh
curl -u 'admin:<password>' -d 'orders_total{shop="demo"} 42' http://victoriametrics:8428/api/v1/import/prometheus
```

大約 30 秒後，查詢 `orders_total` 就看得到。詳見 VictoriaMetrics 文件的 [Data ingestion](https://docs.victoriametrics.com/victoriametrics/data-ingestion/) 和 [OpenTelemetry](https://docs.victoriametrics.com/victoriametrics/integrations/opentelemetry/)。

### 在 Grafana 顯示指標

在同一個專案安裝 `grafana` 範本，**VictoriaMetrics 資料來源**填 `victoriametrics`。表單不會問密碼，Grafana 會自己從機密變數讀取。專案裡已經有 Grafana 的話，新增 **Prometheus** 類型的資料來源，網址填 `http://victoriametrics:8428`，驗證方式選 **Basic authentication**，再填 `admin` 和密碼。詳見 VictoriaMetrics 文件的 [Grafana](https://docs.victoriametrics.com/victoriametrics/integrations/grafana/)。

### 收集需要密碼的應用程式

在 ConfigMap `victoriametrics-scrape` 的 job 加上 `basic_auth` 或 `authorization`。讀得到這個 ConfigMap 的人，也看得到你寫的密碼。VictoriaMetrics 不能存取 Kubernetes API，所以每個目標都要自己寫，使用 `kubernetes_sd_configs` 的 job 找不到任何目標。詳見 VictoriaMetrics 文件的 [How to scrape Prometheus exporters](https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/#how-to-scrape-prometheus-exporters-such-as-node-exporter)。

### 保留更久，或調高記憶體

Deployment 由 operator 管理，所以要改 VMSingle。打開專案的**物件**頁面，打開 VMSingle `victoriametrics`，切換到 YAML 檢視，按**編輯**。修改 `retentionPeriod`，或 `resources` 底下的 `memory`，檢查後套用。服務會重新啟動，這段時間收不到新指標。詳見 VictoriaMetrics 文件的 [Retention](https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/#retention)。

### 刪除後會留下什麼

刪除 VMSingle `victoriametrics` 後，磁碟區 `victoriametrics` 會留在專案裡。不再需要這些指標時，到**物件**頁面刪除這個 PersistentVolumeClaim。

### 備份與還原

- `victoriametrics`：時間序列存在 operator 管理的磁碟區。請到產生的 Deployment 核對掛載路徑。
- `victoriametrics-scrape`：存放抓取目標的 ConfigMap。
- Secret `victoriametrics-auth`：用戶端寫入和查詢都需要 `password`。

先暫停傳送資料。請管理員透過 operator 讓服務在備份期間保持停止，以免複製到不完整的索引。

還原後先核對一筆歷史樣本和抓取目標，再恢復寫入。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 請求回傳 401

沒有帶帳號密碼，或帳號密碼有錯。帳號是 `admin`。密碼請對照機密變數 `victoriametrics-auth` 的 `password`，也看看結尾有沒有多出空格或換行。

### 加了目標，卻看不到應用程式

照「開始使用」轉發連接埠，再打開 `http://localhost:8428/targets`。頁面會列出每個目標和最近一次的錯誤。`connection refused` 或 `no such host` 表示連接埠或 Service 名稱有錯。頁面上沒有那個目標時，打開 `victoriametrics` 服務的**日誌**分頁，找和 `scrape.yaml` 有關的錯誤。設定有錯時，會繼續使用上一份正確的設定。

### 服務因為 OOMKilled 重新啟動

打開 `victoriametrics` 服務的**部署紀錄**，切到**事件**。`OOMKilled` 表示記憶體不夠。請照「設定」調高 `memory`。
