## 簡介

[Loki](https://grafana.com/docs/loki/latest/get-started/overview/) 用來存放和搜尋日誌。它把很多應用程式的日誌集中在一起，應用程式重新啟動後，舊的日誌也還在。

這個範本為一個專案跑一個 Loki，附一個磁碟區，日誌保留 30 天。應用程式把日誌送過來，你在 Grafana 裡看。Loki 沒有網頁，沒有登入機制，也沒有網域，只有同一個專案裡的應用程式連得到。

Loki 不會自己去收集應用程式印出來的內容。應用程式要主動送出日誌，例如用 OpenTelemetry。

## 開始使用

1. 在 Zeabur 開源版打開 `loki` 服務。**概覽**顯示副本已就緒，服務就啟動好了，大約需要半分鐘。它沒有密碼。
2. 讓同一個專案裡的應用程式送出日誌。使用 OpenTelemetry SDK 的應用程式，需要下面這些變數。請加到應用程式的**變數**，並把 `my-app` 換成應用程式的名稱：

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_LOGS_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_LOGS_ENDPOINT=http://loki:3100/otlp/v1/logs
   ```

   這些變數只影響日誌，追蹤和指標可以送到別的地方。
3. 確認日誌有送到。用 kubectl 轉發連接埠，Zeabur 開源版沒有轉發連接埠的介面：

   ```sh
   kubectl -n <namespace> port-forward service/loki 3100
   ```

   在另一個終端機列出送過日誌的應用程式：

   ```sh
   curl http://localhost:3100/loki/api/v1/label/service_name/values
   ```

   結果會有你的應用程式，例如 `"data":["my-app"]`。
4. 在 Grafana 看日誌。在同一個專案安裝 `grafana` 範本，**Loki 資料來源**填 `loki`。已經裝好 Grafana 的話，在 Grafana 打開 **Connections** → **Data sources**，新增 **Loki**，網址填 `http://loki:3100`，不用設定驗證。接著打開 **Explore**，輸入這個查詢：

   ```logql
   {service_name="my-app"}
   ```

## 設定

### 不用 OpenTelemetry 送出日誌

支援 Loki 的日誌函式庫和收集工具，請填這個位址，不用帳號：

```text
http://loki:3100/loki/api/v1/push
```

想先試試看，可以在專案裡有 `curl` 的終端機送出一行：

```sh
curl -H 'Content-Type: application/json' http://loki:3100/loki/api/v1/push \
  -d "{\"streams\":[{\"stream\":{\"app\":\"demo\"},\"values\":[[\"$(date +%s)000000000\",\"hello\"]]}]}"
```

之後用 `{app="demo"}` 就查得到。詳見 Loki 文件的 [Send data to Loki](https://grafana.com/docs/loki/latest/send-data/)。

### 保留更久

打開 `loki` 服務的**變數**，修改 `LOKI_RETENTION`，例如改成 `60d`。服務會重新啟動。空間不夠時，請擴充磁碟區 `loki-data`。詳見 Loki 文件的 [Log retention](https://grafana.com/docs/loki/latest/operations/storage/retention/)。

### 修改其他設定

設定檔在 ConfigMap `loki-config` 裡，Loki 只在啟動時讀取。打開專案的**物件**頁面，打開這個 ConfigMap，切換到 YAML 檢視，按**編輯**修改，檢查後套用。再按 `loki` 服務頁上方的**重新啟動**。詳見 Loki 文件的 [Loki configuration parameters](https://grafana.com/docs/loki/latest/configure/)。

### 備份與還原

- 磁碟區 `loki-data`（`/loki`）：日誌區塊和索引。

先暫停傳送日誌，再停掉 `loki`。邊寫邊複製可能讓索引和日誌對不起來。

還原後用原本的標籤和時段查詢，核對一筆日誌。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 收不到應用程式的日誌

先看應用程式自己的日誌，找和 `loki` 有關的錯誤。確認它在同一個專案裡，連接埠是 `3100`。從其他專案或公開網域連線會逾時。這是刻意的，因為 Loki 沒有登入機制。

### Loki 用狀態碼 400 拒絕日誌

回應裡有原因。`timestamp too old` 或 `entry too far behind` 表示應用程式送出很舊的日誌，或它的時鐘不準。

### 服務因為 OOMKilled 重新啟動

打開 `loki` 服務的**部署紀錄**，切到**事件**。`OOMKilled` 表示記憶體不夠，常見原因是查詢的時間範圍很長。到**設定** → **運算資源**調高**記憶體上限**，或縮短查詢範圍。
