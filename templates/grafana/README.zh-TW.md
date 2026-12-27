## 簡介

[Grafana](https://grafana.com/oss/grafana/) 把指標、日誌和其他資料做成儀表板與告警。資料來自你連接的資料來源，例如 Prometheus、Loki 或 SQL 資料庫。

這個範本在你的網域後面跑一個 Grafana，並附帶專屬的 PostgreSQL 資料庫。公開註冊已關閉，第一次啟動時會建好名為 `admin` 的管理員帳號。

## 開始使用

1. 在 Zeabur 開源版打開 `grafana` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `grafana.example.com`。
2. 以 `admin` 登入。密碼從 `grafana` 服務取得：打開**變數**，按 `GF_SECURITY_ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `grafana-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret grafana-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 登入後在 Grafana 裡改密碼。Grafana 只在建立帳號時讀取這個機密，之後改機密不會改變密碼。
4. 打開 **Connections**，再打開 **Data sources**。你在安裝表單填的服務都已經在這裡。選一個，按頁面底部的 **Test**，確認 Grafana 連得到。要看資料，打開 **Explore**，在上方選那個服務。
5. 想加別的服務，在同一頁按 **Add new data source**。每個範本的說明都寫了要選的類型、位址和密碼。

## 設定

### 修改安裝表單加入的資料來源

Grafana 每次啟動時，都會從 ConfigMap `grafana-datasources` 讀取這些資料來源，所以不能在它的網頁上修改。打開專案的**物件**頁面，打開這個 ConfigMap，切換到 YAML 檢視，按**編輯**。每個檔案是一個資料來源。修改內容，或刪掉檔案來移除資料來源，檢查後套用。再按 `grafana` 服務頁上方的**重新啟動**。詳見 Grafana 文件的 [Provision Grafana](https://grafana.com/docs/grafana/v13.3/administration/provisioning/)。

### 保管加密金鑰

Grafana 用 `grafana-secrets` 裡 `secret-key` 的金鑰，加密資料來源和告警聯絡點的密碼與權杖。請自己留一份備份。機密不見的話，Grafana 就讀不回這些內容，要重新輸入。

### 建立服務帳號權杖

打開 **Administration**，再打開 **Users and access**，然後是 **Service accounts**。建立帳號後選取它，按 **Add service account token**。把權杖當成 Bearer 權杖送出：

```sh
curl -H "Authorization: Bearer <token>" https://grafana.example.com/api/search
```

詳見 Grafana 文件的 [Service accounts](https://grafana.com/docs/grafana/v13.3/administration/service-accounts/)。

### 備份資料

Grafana 把儀表板、使用者和設定存在 `grafana-db` 資料庫，沒有放任何東西在磁碟區。在專案打開 `grafana-db` 資料庫。到**備份**設定 S3 備份。想直接拿到檔案，按**更多** → **匯出**。詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `grafana` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 外掛目錄是空的，或外掛裝不起來

範本關閉了外掛安裝，所以 Grafana 不會下載外掛。要用外掛的話，自己建一個包含該外掛的映像檔，讓 `grafana` 服務改用它。

### Grafana 一直沒啟動

選了 VictoriaMetrics 或 VictoriaTraces，但還沒有密碼時，Pod 會顯示 `CreateContainerConfigError`。到**部署紀錄**的**事件**查看機密變數的名稱。例如，安裝時填了 `metrics`，同一個專案就要有 `metrics-auth`。機密變數裡有了 `password`，Grafana 就會自動啟動。

### 連不到資料來源

Grafana 是從伺服器去連資料來源，不是從你的瀏覽器。請用 `grafana` Pod 連得到的位址，例如同一個專案裡其他服務的叢集內位址。詳見 Grafana 文件的 [Configure data sources](https://grafana.com/docs/grafana/v13.3/datasources/)。
