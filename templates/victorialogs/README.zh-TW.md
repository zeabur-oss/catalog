## 簡介

[VictoriaLogs](https://docs.victoriametrics.com/victorialogs/) 用來存放和搜尋日誌。它附有網頁，可以在同一個地方查看多個應用程式的日誌。

這個範本為一個專案跑一個 VictoriaLogs，由 VictoriaMetrics operator 管理，日誌保留 30 天。它不會自動收集應用程式印出的內容，要由應用程式或日誌收集工具送過來。每個請求都需要密碼。它沒有網域。

以下步驟都用 `victorialogs` 這個名稱。你在安裝表單填了別的名稱時，請換成那個名稱。

## 開始使用

1. 在 Zeabur 開源版打開 `victorialogs` 服務。**概覽**顯示副本已就緒，服務就啟動好了。
2. 帳號是 `admin`。要取得密碼，打開**變數**，按 `httpAuth_password` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `victorialogs-auth` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret victorialogs-auth -o jsonpath='{.data.password}' | base64 -d
   ```

3. 送出同一個專案裡某個應用程式的日誌。這個應用程式要有 OpenTelemetry SDK 或 agent。先把 `<password>` 換成密碼，執行這行取得金鑰：

   ```sh
   printf 'admin:%s' '<password>' | base64
   ```

   接著打開應用程式的**變數**，加上這些變數。`my-app` 換成應用程式的名稱，`<key>` 換成剛才的金鑰：

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_LOGS_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_LOGS_ENDPOINT=http://victorialogs:9428/insert/opentelemetry/v1/logs
   OTEL_EXPORTER_OTLP_LOGS_HEADERS=Authorization=Basic%20<key>
   ```

   這些變數只影響日誌，追蹤和指標可以送到別的地方。
4. 查看日誌。請用 kubectl 轉發連接埠，Zeabur 開源版沒有轉發連接埠的介面：

   ```sh
   kubectl -n <namespace> port-forward service/victorialogs 9428
   ```

   接著打開 `http://localhost:9428/select/vmui/`，用 `admin` 登入，查詢 `*`，就會看到最近幾分鐘的所有日誌。查詢 `{service.name="my-app"}`，只會看到你的應用程式。

## 設定

### 用其他方式送出日誌

同一個專案裡的應用程式和收集工具，用 `http://victorialogs:9428` 連線，帳號是 `admin`，再加上密碼。

- Grafana Alloy、Promtail 等支援 Loki 的工具，用 basic auth 寫到 `http://victorialogs:9428/insert/loki/api/v1/push`。
- 能送出 HTTP 請求的程式，都可以送出一行一筆的 JSON。想先試試看，可以在專案裡有 `curl` 的終端機執行這段，時間填 `0` 代表現在：

  ```sh
  curl -u 'admin:<password>' -H 'Content-Type: application/stream+json' \
    -d '{"app":"demo","message":"hello","time":"0"}' \
    'http://victorialogs:9428/insert/jsonline?_stream_fields=app&_msg_field=message&_time_field=time'
  ```

  接著查詢 `{app="demo"}`，就看得到這一行。

Fluent Bit、Vector 等工具的設定，請見 VictoriaLogs 文件的 [Data ingestion](https://docs.victoriametrics.com/victorialogs/data-ingestion/)。

### 搜尋日誌

查詢語法是 LogsQL。`error` 在所有日誌裡找這個字，`{app="demo"} error` 只找一個應用程式，`_time:1h error` 只找最近一小時。詳見 VictoriaLogs 文件的 [LogsQL](https://docs.victoriametrics.com/victorialogs/logsql/)。

`grafana` 範本不能顯示這些日誌，因為 Grafana 要另外安裝外掛才行。想在 Grafana 看日誌時，請改用 `loki` 範本。

### 保留更久，或調高記憶體

Deployment 由 operator 管理，所以要改 VLSingle。打開專案的**物件**頁面，打開 VLSingle `victorialogs`，切換到 YAML 檢視，按**編輯**。修改 `retentionPeriod`，或 `resources` 底下的 `memory`，檢查後套用。服務會重新啟動，這段時間收不到新日誌。詳見 VictoriaLogs 文件的 [Retention](https://docs.victoriametrics.com/victorialogs/#retention)。

### 刪除後會留下什麼

刪除 VLSingle `victorialogs` 後，磁碟區 `victorialogs` 會留在專案裡。不再需要這些日誌時，到**物件**頁面刪除這個 PersistentVolumeClaim。

### 備份與還原

- `victorialogs`：日誌存在 operator 管理的磁碟區。請到產生的 Deployment 核對掛載路徑。
- Secret `victorialogs-auth`：用戶端寫入和查詢都需要 `password`。

先暫停傳送資料。請管理員透過 operator 讓服務在備份期間保持停止，以免複製到不完整的索引。

還原後先核對指定時段的一筆日誌，再恢復寫入。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 請求回傳 401

沒有帶帳號密碼，或帳號密碼有錯。帳號是 `admin`。密碼請對照機密變數 `victorialogs-auth` 的 `password`，也看看結尾有沒有多出空格或換行。用 `<key>` 連線時，請重新產生一次。

### 收不到應用程式的日誌

在應用程式的日誌裡找和 `victorialogs` 有關的錯誤。確認應用程式在同一個專案裡，而且網址以 `/insert/opentelemetry/v1/logs` 結尾。時間比保留期限更舊，或比現在晚兩天以上的日誌，都會被丟棄。

### 服務因為 OOMKilled 重新啟動

打開 `victorialogs` 服務的**部署紀錄**，切到**事件**。`OOMKilled` 表示記憶體不夠。請照「設定」調高 `memory`。
