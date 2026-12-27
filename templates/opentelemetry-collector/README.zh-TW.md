## 簡介

[OpenTelemetry Collector](https://opentelemetry.io/docs/collector/) 讓專案裡的應用程式把追蹤、指標和日誌都送到同一個位址，再由它轉送到你選的服務。應用程式不需要知道這些服務的位址和密碼。

這個範本執行 Collector 的 contrib 版本，可以搭配 VictoriaMetrics、VictoriaLogs、VictoriaTraces、Loki 和 Tempo 範本，在安裝表單填入它們的服務名稱就能連接。都沒填時，Collector 只會在日誌裡記下收到多少資料。

## 開始使用

1. 在 Zeabur 開源版打開 `opentelemetry-collector` 服務。**概覽**顯示副本已就緒，就可以使用了。
2. 從同一個專案的應用程式送資料。應用程式要有 OpenTelemetry SDK 或代理程式。在應用程式的**變數**加入這些設定，把 `my-app` 換成應用程式的名稱：

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_EXPORTER_OTLP_ENDPOINT=http://opentelemetry-collector:4318
   OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf
   OTEL_TRACES_EXPORTER=otlp
   OTEL_METRICS_EXPORTER=otlp
   OTEL_LOGS_EXPORTER=otlp
   ```

   不需要的資料，就把那一項設成 `none`。要用 gRPC 時，連接埠改成 `4317`，協定改成 `grpc`。
3. 使用一次應用程式，再打開 `opentelemetry-collector` 服務的**日誌**分頁。`Traces`、`Metrics`、`Logs` 開頭的內容會顯示收到多少資料。
4. 到存放資料的服務查看，例如用 Grafana。`grafana` 範本的安裝表單也能連接同樣的服務。

## 設定

### 新增或修改目的地

連線設定在 ConfigMap `opentelemetry-collector-config`，每個服務一個檔案。打開專案的**物件**頁面，打開這個 ConfigMap，切換到 YAML 檢視，按**編輯**。例如，這樣會把追蹤送到 `tempo` 服務：

```yaml
  tempo.yaml: |
    exporters:
      otlp_http/tempo:
        endpoint: http://tempo:4318
        sending_queue: {batch: {}}
    service:
      pipelines:
        traces/tempo: {receivers: [otlp], processors: [memory_limiter], exporters: [otlp_http/tempo]}
```

要移除某個服務，就把它的檔案改成 `"{}"`。檢查後套用，再按服務頁上方的**重新啟動**。

### 送到其他服務

在同一個 ConfigMap 的 `custom.yaml` 放入其他 [exporter](https://opentelemetry.io/docs/collector/components/exporter/)，並像上面的例子一樣給它自己的 pipeline。金鑰不要寫在 ConfigMap 裡：加到**變數**，再在檔案裡寫 `${env:MY_KEY}`。

### 指標與 Prometheus

`prometheus` 範本會自己向應用程式收集指標，不接收 Collector 送來的資料。要讓指標經過 Collector，請用 `victoriametrics` 範本。

## 疑難排解

### 應用程式連不到 Collector

確認應用程式在同一個專案。從其他專案或公開網域連線會逾時，這是刻意的，因為 Collector 沒有登入機制。連接埠 `4318` 要用 `http/protobuf`，`4317` 要用 `grpc`。

### Collector 一直沒啟動

如果選了 VictoriaMetrics、VictoriaLogs 或 VictoriaTraces，Collector 會等到有密碼才啟動。Pod 顯示 `CreateContainerConfigError` 時，打開**部署紀錄**，切到**事件**，看是哪個機密變數還沒建立，或裡面少了 `password`。例如，服務名稱填 `logs`，同一個專案就要有 `logs-auth`。機密變數裡有了 `password`，Collector 就會自動啟動。

### Collector 收到資料，但目的地沒有

打開**日誌**分頁，找 `Exporting failed`，那一行會寫出是哪個服務。錯誤裡有 `lookup` 表示服務名稱不對。

### 服務因 OOMKilled 重新啟動

打開**部署紀錄**，切到**事件**。`OOMKilled` 表示 Collector 的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。

詳見 Zeabur 開源版文件的[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。
