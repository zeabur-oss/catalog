## 簡介

[Mattermost](https://mattermost.com/) 是團隊聊天伺服器，有頻道、私訊和檔案分享。這個範本用的是 Team Edition 映像檔，由 Mattermost, Inc. 以 MIT 授權釋出。

這個範本只能在 amd64 節點上執行，因為映像檔沒有 arm64 版本。叢集只有 arm64 節點時，`mattermost` 服務會一直等不到節點。

這個範本在你的網域後面跑一個 Mattermost，並附帶專屬的 PostgreSQL 資料庫。檔案放在 10 GiB 的磁碟區。第一次啟動時會建好名為 `admin` 的管理員帳號。加入需要邀請，外掛已關閉。

## 開始使用

1. 在 Zeabur 開源版打開 `mattermost` 服務。**概覽**顯示副本已就緒，服務就啟動好了。第一次啟動要先設定資料庫，會多等幾分鐘。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `chat.example.com`。Pod 裡的設定容器註冊好 `admin` 之後，副本才會就緒，網域才會收到流量。
2. 以 `admin` 登入。密碼從 `mattermost` 服務取得：打開**變數**，按 `ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `mattermost-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret mattermost-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 登入後在 Mattermost 裡改密碼。範本只在第一次建立帳號，之後改機密不會改變密碼。
4. 建立第一個團隊，再邀請大家加入。

## 設定

### 設定電子郵件

Mattermost 預設沒有郵件伺服器，設好之前，郵件邀請、重設密碼和郵件通知都不能用。以 `admin` 登入，打開系統主控台，在 Environment 底下填寫 SMTP 設定。詳見 Mattermost 文件的 [Environment configuration settings](https://docs.mattermost.com/administration-guide/configure/environment-configuration-settings.html)。

### 備份與還原

- `mattermost-db`：使用者、頻道和訊息。
- 磁碟區 `mattermost-data`（`/mattermost/data`）：訊息附件和其他上傳檔案。
- Secret `mattermost-secrets`：`admin-password` 是初始密碼。改過密碼後，請另存目前的管理員密碼。

備份期間先停止 Mattermost，讓檔案和資料庫的內容一致：

1. 到 `mattermost` 的**設定** → **備份**，按**備份這個磁碟**。這要先裝 K8up，設定一次就好。詳見[設定磁碟備份](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/volumes/#設定磁碟備份)。
2. 到服務的**設定** → **副本與資源**，把**副本數**設為 0，或執行 `kubectl -n <namespace> scale deployment/mattermost --replicas=0`。等服務停止後再繼續。
3. 打開 `mattermost-db`，按**更多** → **匯出**。
4. 在磁碟旁按**立即備份**。檢查並套用變更。等磁碟顯示**成功**。
5. 全部備份完成後，把**副本數**調回 1。

資料庫和磁碟的排程備份在不同時間執行，內容可能對不上。詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

還原後打開頻道裡的舊訊息，下載附件。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `mattermost` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### Pod 啟動失敗並出現 exec format error

Mattermost Team Edition 映像檔只提供 amd64，所以 `mattermost` 服務不能在 arm64 節點上執行。
