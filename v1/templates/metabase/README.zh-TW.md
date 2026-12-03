## 簡介

[Metabase](https://www.metabase.com/) 讓大家不用寫 SQL，也能對資料提問，並把答案放上儀表板。資料從你連接的資料庫讀取。

這個範本在你的網域後面跑開源版的 Metabase，並附帶專屬的 PostgreSQL 資料庫，存放設定、問題和儀表板。部署時會由設定 Job 建好第一個管理員。

## 開始使用

1. 在 Zeabur 開源版打開 `metabase` 服務。**概覽**顯示副本已就緒，服務就啟動好了。第一次啟動時，Metabase 要先準備資料庫，可能得等幾分鐘。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `metabase.example.com`。
2. 設定 Job 會用你在安裝表單填的 Email 建立管理員，所以不會出現設定精靈。取得密碼：在 `metabase` 服務打開**環境變數**，在**來自設定檔和機密變數**點 `metabase-secrets`，再按 `admin-password` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `metabase-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret metabase-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 用那組 Email 和密碼登入。需要的話可以在 Metabase 裡改密碼。Metabase 只在建立帳號時讀取這個機密，之後改機密不會改變密碼。
4. 在 **Admin settings** 打開 **Databases**，按 **Add a database**，連接第一個資料來源。

## 設定

### 保管加密金鑰

Metabase 用 `metabase-secrets` 裡 `encryption-key` 的金鑰，加密你加入的資料庫的連線資訊。請自己留一份備份。機密不見的話，Metabase 就讀不回這些資訊，要重新輸入。詳見 Metabase 文件的 [Encrypting your database connection](https://www.metabase.com/docs/v0.65/databases/encrypting-details-at-rest)。

### 連接你的資料

請給 Metabase 一個只能讀取的資料庫使用者。詳見 Metabase 文件的 [Adding and managing databases](https://www.metabase.com/docs/v0.65/databases/connecting)。

### 備份資料

Metabase 把問題、儀表板、使用者和設定存在 `metabase-db` 資料庫，沒有任何資料放在磁碟區。在專案打開 `metabase-db`，到**備份**設定 S3 備份。想直接拿到檔案，按**更多** → **匯出**。詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `metabase` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 出現設定精靈

設定 Job 沒有完成。請在精靈裡自己建立管理員，再查看 `metabase-setup` Job 的日誌。Metabase 只在還沒有任何使用者時，才允許呼叫設定 API。
