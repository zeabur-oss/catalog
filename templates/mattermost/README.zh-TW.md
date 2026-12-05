## 簡介

[Mattermost](https://mattermost.com/) 是團隊聊天伺服器，有頻道、私訊和檔案分享。這個範本用的是 Team Edition 映像檔，由 Mattermost, Inc. 以 MIT 授權釋出。

這個範本只能在 amd64 節點上執行，因為映像檔沒有 arm64 版本。叢集只有 arm64 節點時，`mattermost` 服務會一直等不到節點。

這個範本在你的網域後面跑一個 Mattermost，並附帶專屬的 PostgreSQL 資料庫。檔案放在 10 GiB 的磁碟區。第一次啟動時會建好名為 `admin` 的管理員帳號。加入需要邀請，外掛已關閉。

## 開始使用

1. 在 Zeabur 開源版打開 `mattermost` 服務。**概覽**顯示副本已就緒，服務就啟動好了。第一次啟動要先設定資料庫，會多等幾分鐘。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `chat.example.com`。Pod 裡的設定容器註冊好 `admin` 之後，副本才會就緒，網域才會收到流量。
2. 以 `admin` 登入。密碼從 `mattermost` 服務取得：打開**環境變數**，在**來自設定檔和機密變數**點 `mattermost-secrets`，再按 `admin-password` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `mattermost-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret mattermost-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 登入後在 Mattermost 裡改密碼。範本只在第一次建立帳號，之後改機密不會改變密碼。
4. 建立第一個團隊，再邀請大家加入。

## 設定

### 設定電子郵件

Mattermost 預設沒有郵件伺服器，設好之前，郵件邀請、重設密碼和郵件通知都不能用。以 `admin` 登入，打開系統主控台，在 Environment 底下填寫 SMTP 設定。詳見 Mattermost 文件的 [Environment configuration settings](https://docs.mattermost.com/administration-guide/configure/environment-configuration-settings.html)。

### 備份資料

Mattermost 把使用者、頻道和訊息存在 `mattermost-db` 資料庫。在專案打開 `mattermost-db`，到**備份**設定 S3 備份。想直接拿到檔案，按**更多** → **匯出**。上傳的檔案放在磁碟區 `mattermost-data`，掛載在 `/mattermost/data`。用 `mattermost` 服務的**檔案**分頁複製。資料夾很大時，改用 kubectl。`kubectl -n <namespace> get pods` 會列出副本名稱：

```sh
kubectl -n <namespace> cp <replica>:/mattermost/data ./mattermost-data
```

詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `mattermost` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### Pod 啟動失敗並出現 exec format error

Mattermost Team Edition 映像檔只提供 amd64，所以 `mattermost` 服務不能在 arm64 節點上執行。
