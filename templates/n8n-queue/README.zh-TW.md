## 簡介

[n8n](https://github.com/n8n-io/n8n) 是工作流程自動化工具。你用節點把應用程式和服務串起來，n8n 會依觸發條件或排程執行工作流程。

這個範本在你的網域後面以佇列模式跑 n8n，並附帶專屬的 PostgreSQL 資料庫和 Dragonfly 佇列。`n8n` 服務提供編輯器、接收 Webhook 和觸發器，並把每次正式執行放進佇列。`n8n-worker` 服務從佇列取出執行並跑完。Code 節點在任務執行器裡執行：`n8n` 服務用獨立的 `task-runner` Pod，每個 worker Pod 裡則各有一個 `task-runner` 容器。擁有者帳號會在啟動時建好，所以不會出現設定畫面。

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

4. 機密 `n8n-secrets` 裡還有 `runner-token`，這是 n8n 和 task runner 彼此信任用的共用機密。它也存著 `redis-password`，是 `n8n-dragonfly` 佇列的密碼。日常使用兩個都不需要。在**變數**分頁的名稱是 `N8N_RUNNERS_AUTH_TOKEN` 和 `QUEUE_BULL_REDIS_PASSWORD`。不用 Zeabur 開源版時，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret n8n-secrets -o jsonpath='{.data.runner-token}' | base64 -d
   ```

## 設定

### 更換擁有者密碼

n8n 每次啟動都會用安裝表單和機密變數設定擁有者帳號，並在介面裡把擁有者資料顯示為唯讀。要換密碼，在 `n8n` 服務打開**變數**，按**編輯**，再按 `OWNER_PASSWORD` 下方的**到機密變數修改**。填入新的 `owner-password`，按**加入變更**，再按**儲存**。在跳出的視窗按**一併重新啟動**，然後套用變更。

詳見 n8n 文件的 [Change the instance owner email](https://docs.n8n.io/deploy/host-n8n/configure-n8n/change-instance-owner-email)。

### 用 Webhook 呼叫工作流程

Webhook 節點有兩個網址。測試網址在你選 Listen for Test Event 時有效，並會在編輯器顯示收到的資料。正式網址在你發布工作流程後有效。兩個網址都以你的網域開頭。詳見 n8n 文件的 [Webhook node](https://docs.n8n.io/integrations/builtin/core-nodes/n8n-nodes-base.webhook/)。

### 增加 worker

每個 worker 同時最多跑 10 個執行。要跑更多，調高 `n8n-worker` 服務的副本數。在 Zeabur 開源版，到**設定**修改。每個 worker 都會連到資料庫，所以加很多 worker 時要留意資料庫的連線數和記憶體。詳見 n8n 文件的 [Queue mode](https://docs.n8n.io/hosting/scaling/queue-mode/)。

你在編輯器裡啟動的執行在 `n8n` 服務上跑，所以你能看到它執行的過程。觸發器、排程和正式 Webhook 的執行則在 worker 上跑。

### 備份或搬移資料

n8n 把工作流程、憑證和執行紀錄存在 `n8n-db` 資料庫。在佇列模式下，工作流程存下的檔案（例如二進位資料）也存在資料庫裡。備份要有資料庫和加密金鑰，要搬到另一個 n8n 時，還要匯出工作流程和憑證。`n8n-dragonfly` 佇列每五分鐘和停止時會在自己的磁碟區存一份快照，所以重新啟動後，還在佇列裡的執行不會遺失。

1. 備份資料庫。在專案打開 `n8n-db` 資料庫。到**備份**設定 S3 備份。想直接拿到檔案，按**更多** → **匯出**。詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。
2. 留好「開始使用」裡的加密金鑰。沒有它，n8n 讀不了已儲存的憑證。
3. 匯出工作流程和憑證。按 `n8n` 服務頁上方的**終端機**，執行：

   ```sh
   n8n export:workflow --backup --output=/home/node/.n8n/backups/workflows/
   n8n export:credentials --backup --output=/home/node/.n8n/backups/credentials/
   ```

   接著到 `n8n` 服務的**檔案**分頁，下載這兩個資料夾。不要下載整個磁碟區，資料夾太大會逾時。

要搬到另一個 n8n，先在新 `n8n` 服務的**檔案**分頁上傳這兩個資料夾，再用**終端機**匯入：

```sh
n8n import:workflow --separate --input=<workflows folder>
n8n import:credentials --separate --input=<credentials folder>
```

新的 n8n 必須用同一把加密金鑰，否則讀不了憑證。做不到時，在 `n8n export:credentials` 加上 `--decrypted`。這個檔案裡的憑證是明文，匯入後要刪掉。匯出的內容不含使用者、執行紀錄、變數和實例設定。

詳見 n8n 文件的 [Back up and restore](https://docs.n8n.io/deploy/host-n8n/keep-n8n-running/backup-and-restore) 和 [Use the command line](https://docs.n8n.io/deploy/host-n8n/configure-n8n/use-the-command-line)。

## 疑難排解

### 頁面顯示 502、打不開或一直重新連線

在 Zeabur 開源版打開 `n8n` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。服務很慢或一直重新連線，也常是記憶體不夠，同樣檢查**事件**和**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### Code 節點不執行

在編輯器裡，Code 節點在 `task-runner` 服務裡執行，它用 `runner-token` 連到 n8n。在 Zeabur 開源版打開 `task-runner` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。正式執行時，它們在 worker Pod 的 `task-runner` 容器裡執行，請看 `n8n-worker` 服務的**日誌**分頁。

詳見 n8n 文件的 [Task runners](https://docs.n8n.io/deploy/host-n8n/configure-n8n/set-up-task-runners)。

### 正式執行一直在排隊

worker 從 `n8n-dragonfly` 佇列取出執行。在 Zeabur 開源版打開 `n8n-worker` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。worker 連到資料庫和佇列之後才會就緒。連不到佇列時，確認 `n8n-dragonfly` 的 Pod 正在執行。
