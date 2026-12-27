## 簡介

[n8n](https://github.com/n8n-io/n8n) 是工作流程自動化工具。你用節點把應用程式和服務串起來，n8n 會依觸發條件或排程執行工作流程。

這個範本在你的網域後面跑一個 n8n，並附帶專屬的 PostgreSQL 資料庫。Code 節點在獨立的 `task-runner` Pod 裡執行。擁有者帳號會在啟動時建好，所以不會出現設定畫面。

## 開始使用

1. 在 Zeabur 開源版打開 `n8n` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `n8n.example.com`。
2. 用你在安裝表單填的擁有者 Email 登入。密碼從 `n8n` 服務取得：打開**變數**，按 `OWNER_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `n8n-secrets` 的 `owner-password`：

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.owner-password}' | base64 -d
   ```

3. 把加密金鑰另外備份到安全的地方。n8n 用這把金鑰加密它儲存的憑證。取得方式相同：在**變數**按 `N8N_ENCRYPTION_KEY` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `n8n-secrets` 的 `encryption-key`：

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.encryption-key}' | base64 -d
   ```

4. 機密 `n8n-secrets` 裡還有 `runner-token`，這是 n8n 和 task runner 彼此信任用的共用機密。日常使用不需要它。在**變數**分頁的名稱是 `N8N_RUNNERS_AUTH_TOKEN`。不用 Zeabur 開源版時，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.runner-token}' | base64 -d
   ```

## 設定

### 更換擁有者密碼

n8n 每次啟動都會用安裝表單和機密變數設定擁有者帳號，並在介面裡把擁有者資料顯示為唯讀。要換密碼，在 `n8n` 服務打開**變數**，按**編輯**，再按 `OWNER_PASSWORD` 下方的**到機密變數修改**。填入新的 `owner-password`，按**加入變更**，再按**儲存**。在跳出的視窗按**一併重新啟動**，然後套用變更。

詳見 n8n 文件的 [Change the instance owner email](https://docs.n8n.io/deploy/host-n8n/configure-n8n/change-instance-owner-email)。

### 用 Webhook 呼叫工作流程

Webhook 節點有兩個網址。測試網址在你選 Listen for Test Event 時有效，並會在編輯器顯示收到的資料。正式網址在你發布工作流程後有效。兩個網址都以你的網域開頭。詳見 n8n 文件的 [Webhook node](https://docs.n8n.io/integrations/builtin/core-nodes/n8n-nodes-base.webhook/)。

### 備份與還原

- `n8n-db`：工作流程、憑證和執行紀錄。
- 磁碟區 `n8n-data`（`/home/node/.n8n`）：設定和工作流程檔案，包含 `/home/node/.n8n/binaryData`。資料庫和匯出的工作流程都不含這些檔案。
- Secret `n8n-secrets`：少了原本的 `encryption-key`，n8n 就讀不到已儲存的憑證。

備份期間先停止 n8n，讓檔案和資料庫的內容一致：

1. 到 `n8n` 的**設定** → **備份**，按**備份這個磁碟**。這要先裝 K8up，設定一次就好。詳見[設定磁碟備份](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/volumes/#設定磁碟備份)。
2. 執行 `kubectl -n <namespace> scale deployment n8n task-runner --replicas=0`。也可以到這些服務的**設定** → **副本與資源**，分別把**副本數**設為 0。等服務都停止後再繼續。
3. 打開 `n8n-db`，按**更多** → **匯出**。
4. 在磁碟旁按**立即備份**。檢查並套用變更。等磁碟顯示**成功**。
5. 全部備份完成後，把各服務的**副本數**調回 1。

資料庫和磁碟的排程備份在不同時間執行，內容可能對不上。詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

要找回 `binaryData`，請到**備份**還原 `n8n-data` 磁碟。詳見 n8n 文件的 [Binary data environment variables](https://docs.n8n.io/hosting/configuration/environment-variables/binary-data/)。

只有搬到另一個 n8n 時才需要匯出工作流程和憑證。啟動 `n8n` 服務後，在終端機執行：

```sh
n8n export:workflow --backup --output=/home/node/.n8n/backups/workflows/
n8n export:credentials --backup --output=/home/node/.n8n/backups/credentials/
```

到**檔案**分頁下載這兩個資料夾，每個資料夾會下載成一個 `.tar` 檔。解壓縮後，到新 `n8n` 服務的**檔案**分頁建立兩個資料夾，把檔案分別上傳進去。接著在終端機執行：

```sh
n8n import:workflow --separate --input=<workflows folder>
n8n import:credentials --separate --input=<credentials folder>
```

新的 n8n 必須用同一把加密金鑰，否則讀不了憑證。做不到時，在 `n8n export:credentials` 加上 `--decrypted`。這個檔案裡的憑證是明文，匯入後要刪掉。匯出的內容不含使用者、執行紀錄、變數和實例設定。

詳見 n8n 文件的 [Back up and restore](https://docs.n8n.io/deploy/host-n8n/keep-n8n-running/backup-and-restore) 和 [Use the command line](https://docs.n8n.io/deploy/host-n8n/configure-n8n/use-the-command-line)。

還原後核對一筆執行紀錄，用儲存的測試憑證跑一次工作流程。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502、打不開或一直重新連線

在 Zeabur 開源版打開 `n8n` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。服務很慢或一直重新連線，也常是記憶體不夠，同樣檢查**事件**和**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### Code 節點不執行

Code 節點在 `task-runner` 服務裡執行，它用 `runner-token` 連到 n8n。在 Zeabur 開源版打開 `task-runner` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。

詳見 n8n 文件的 [Task runners](https://docs.n8n.io/deploy/host-n8n/configure-n8n/set-up-task-runners)。
