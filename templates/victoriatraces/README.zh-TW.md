## 簡介

[VictoriaTraces](https://docs.victoriametrics.com/victoriatraces/) 用來存放追蹤。一筆追蹤會記錄一個請求經過哪些應用程式，每一步花了多少時間。

這個範本為一個專案跑一個 VictoriaTraces，由 VictoriaMetrics operator 管理，追蹤保留 14 天。應用程式用 OpenTelemetry 送出追蹤，你在 Grafana 查看。每個請求都需要密碼。它沒有網域。

以下步驟都用 `victoriatraces` 這個名稱。你在安裝表單填了別的名稱時，請換成那個名稱。

## 開始使用

1. 在 Zeabur 開源版打開 `victoriatraces` 服務。**概覽**顯示副本已就緒，服務就啟動好了。
2. 帳號是 `admin`。要取得密碼，打開**變數**，按 `httpAuth_password` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `victoriatraces-auth` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret victoriatraces-auth -o jsonpath='{.data.password}' | base64 -d
   ```

3. 送出同一個專案裡某個應用程式的追蹤。這個應用程式要有 OpenTelemetry SDK 或 agent。先把 `<password>` 換成密碼，執行這行取得金鑰：

   ```sh
   printf 'admin:%s' '<password>' | base64
   ```

   接著打開應用程式的**變數**，加上這些變數。`my-app` 換成應用程式的名稱，`<key>` 換成剛才的金鑰：

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_TRACES_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://victoriatraces:10428/insert/opentelemetry/v1/traces
   OTEL_EXPORTER_OTLP_TRACES_HEADERS=Authorization=Basic%20<key>
   ```

   這些變數只影響追蹤，日誌和指標可以送到別的地方。
4. 使用一次應用程式，再確認追蹤有送到。請用 kubectl 轉發連接埠，Zeabur 開源版沒有轉發連接埠的介面：

   ```sh
   kubectl -n <namespace> port-forward service/victoriatraces 10428
   ```

   接著打開 `http://localhost:10428/select/vmui/`，用 `admin` 登入，查詢 `{resource_attr:service.name="my-app"}`。幾秒後會列出應用程式的 span，也就是追蹤裡的每一步。
5. 在 Grafana 查看追蹤。在同一個專案安裝 `grafana` 範本，**VictoriaTraces 資料來源**填 `victoriatraces`。表單不會問密碼，Grafana 會自己從機密變數讀取。已經裝好 Grafana 的話，在 Grafana 打開 **Connections** → **Data sources**，新增 **Jaeger**，網址填 `http://victoriatraces:10428/select/jaeger`，驗證方式選 **Basic authentication**，再填 `admin` 和密碼。接著打開 **Explore**，在 **Service Name** 選你的應用程式。

## 設定

### 只能用 gRPC 的應用程式

VictoriaTraces 在這裡只用 HTTP 接收追蹤。它的 gRPC 連接埠不能要求密碼，所以沒有開啟。請把應用程式的協定改成 `http/protobuf`，或在中間放一個 OpenTelemetry Collector。詳見 VictoriaTraces 文件的 [Data ingestion](https://docs.victoriametrics.com/victoriatraces/data-ingestion/)。

### 保留更久，或調高記憶體

Deployment 由 operator 管理，所以要改 VTSingle。打開專案的**物件**頁面，打開 VTSingle `victoriatraces`，切換到 YAML 檢視，按**編輯**。修改 `retentionPeriod`，或 `resources` 底下的 `memory`，檢查後套用。服務會重新啟動，這段時間收不到新追蹤。詳見 VictoriaTraces 文件的 [Retention](https://docs.victoriametrics.com/victoriatraces/#retention)。

### 刪除後會留下什麼

刪除 VTSingle `victoriatraces` 後，磁碟區 `victoriatraces` 會留在專案裡。不再需要這些追蹤時，到**物件**頁面刪除這個 PersistentVolumeClaim。

### 備份與還原

- `victoriatraces`：追蹤資料存在 operator 管理的磁碟區。請到產生的 Deployment 核對掛載路徑。
- Secret `victoriatraces-auth`：用戶端寫入和查詢都需要 `password`。

先暫停傳送資料。請管理員透過 operator 讓服務在備份期間保持停止，以免複製到不完整的索引。

還原後先核對一筆已知 ID 的追蹤紀錄，再恢復寫入。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 請求回傳 401

沒有帶帳號密碼，或帳號密碼有錯。帳號是 `admin`。密碼請對照機密變數 `victoriatraces-auth` 的 `password`，也看看結尾有沒有多出空格或換行。用 `<key>` 連線時，請重新產生一次。

### 收不到應用程式的追蹤

在應用程式的日誌裡找和 `victoriatraces` 有關的錯誤。確認應用程式在同一個專案裡，協定是 `http/protobuf`，而且網址以 `/insert/opentelemetry/v1/traces` 結尾。

### 服務因為 OOMKilled 重新啟動

打開 `victoriatraces` 服務的**部署紀錄**，切到**事件**。`OOMKilled` 表示記憶體不夠。請照「設定」調高 `memory`，或讓應用程式少送一些追蹤，例如用 `OTEL_TRACES_SAMPLER=parentbased_traceidratio` 和 `OTEL_TRACES_SAMPLER_ARG=0.1` 每十筆送一筆。
