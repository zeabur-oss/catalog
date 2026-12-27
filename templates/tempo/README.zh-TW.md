## 簡介

[Tempo](https://grafana.com/docs/tempo/latest/introduction/) 用來存放追蹤（trace）。一筆追蹤會記錄一個請求經過哪些應用程式，以及每一步花了多久。

這個範本為一個專案跑一個 Tempo，附一個磁碟區，追蹤保留 14 天。應用程式用 OpenTelemetry 把追蹤送過來，你在 Grafana 裡看。Tempo 沒有網頁，沒有登入機制，也沒有網域，只有同一個專案裡的應用程式連得到。

## 開始使用

1. 在 Zeabur 開源版打開 `tempo` 服務。**概覽**顯示副本已就緒，服務就啟動好了。它沒有密碼。
2. 讓同一個專案裡的應用程式送出追蹤。應用程式要先裝好 OpenTelemetry SDK 或代理程式。把下面這些變數加到應用程式的**變數**，並把 `my-app` 換成應用程式的名稱：

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_TRACES_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://tempo:4318/v1/traces
   ```

   這些變數只影響追蹤，日誌和指標可以送到別的地方。
3. 用一次應用程式，再確認追蹤有送到。用 kubectl 轉發連接埠，Zeabur 開源版沒有轉發連接埠的介面：

   ```sh
   kubectl -n <namespace> port-forward service/tempo 3200
   ```

   在另一個終端機列出最近的追蹤：

   ```sh
   curl http://localhost:3200/api/search
   ```

   結果的 `rootServiceName` 會是你的應用程式。新的追蹤可能要等半分鐘才會出現。這裡只列出最近幾分鐘的追蹤。
4. 在 Grafana 看追蹤。在同一個專案安裝 `grafana` 範本，**Tempo 資料來源**填 `tempo`。已經裝好 Grafana 的話，在 Grafana 打開 **Connections** → **Data sources**，新增 **Tempo**，網址填 `http://tempo:3200`，不用設定驗證。接著打開 **Explore**，選 **Search**，在 **Service Name** 選你的應用程式。

## 設定

### 用 gRPC 送出追蹤

有些應用程式和收集工具用 gRPC 傳送 OTLP。請改用連接埠 `4317`，不要加路徑：

```sh
OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=grpc
OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://tempo:4317
```

這個範本只接受 OTLP。應用程式送的是 Zipkin 或 Jaeger 格式時，中間要加一個 OpenTelemetry Collector。詳見 Tempo 文件的 [Instrument for distributed tracing](https://grafana.com/docs/tempo/latest/set-up-for-tracing/instrument-send/)。

### 保留更久

打開 `tempo` 服務的**變數**，修改 `TEMPO_RETENTION`，例如改成 `30d`。服務會重新啟動。空間不夠時，請擴充磁碟區 `tempo-data`。

### 修改其他設定

設定檔在 ConfigMap `tempo-config` 裡，Tempo 只在啟動時讀取。打開專案的**物件**頁面，打開這個 ConfigMap，切換到 YAML 檢視，按**編輯**修改，檢查後套用。再按 `tempo` 服務頁上方的**重新啟動**。詳見 Tempo 文件的 [Configuration](https://grafana.com/docs/tempo/latest/configuration/)。

### 備份與還原

- 磁碟區 `tempo-data`（`/var/tempo`）：追蹤資料區塊和預寫式日誌。

先暫停傳送追蹤資料，再停掉 `tempo`。

還原後用舊的追蹤 ID 查詢，比對各個 span。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 收不到應用程式的追蹤

看應用程式的日誌，找和 `tempo` 有關的錯誤。連接埠 `4318` 要搭配 `http/protobuf` 和路徑 `/v1/traces`；連接埠 `4317` 要搭配 `grpc`，不加路徑。也要確認應用程式在同一個專案裡。從其他專案或公開網域連線會逾時。這是刻意的，因為 Tempo 沒有登入機制。

### 服務因為 OOMKilled 重新啟動

打開 `tempo` 服務的**部署紀錄**，切到**事件**。`OOMKilled` 表示記憶體不夠。到**設定** → **運算資源**調高**記憶體上限**，或讓應用程式少送一點追蹤。例如設定 `OTEL_TRACES_SAMPLER=parentbased_traceidratio` 和 `OTEL_TRACES_SAMPLER_ARG=0.1`，每十筆只送一筆。
