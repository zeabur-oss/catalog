## 簡介

[Supabase](https://github.com/supabase/supabase) 是開源的 Postgres 開發平台。它替 PostgreSQL 資料庫加上 REST API、使用者登入、即時更新、檔案儲存，以及統一管理這些功能的 Studio 管理介面。

這個範本在你的網域後面執行官方 [Docker 部署](https://supabase.com/docs/guides/self-hosting/docker) 的服務。`supabase` 服務是 API 閘道，在 `/rest/v1`、`/auth/v1`、`/realtime/v1` 和 `/storage/v1` 提供 API，在網域根目錄提供 Studio。閘道後面是 `supabase-db`（Supabase 版的 PostgreSQL）、`supabase-auth`、`supabase-rest`、`supabase-realtime`、`supabase-storage`、`supabase-meta` 和 `supabase-studio`。

### 安裝前

所有服務合計要求約 0.7 CPU 和 1.5 GiB 記憶體，尖峰時最多可用到 11 CPU 和 7 GiB。叢集上至少要預留 2 CPU 和 4 GiB 的空間。範本還會建立三個磁碟區，資料庫 10 GiB、上傳檔案 10 GiB、Studio 儲存的 SQL 片段 1 GiB。

範本沒有包含 Edge Functions、Logflare 分析與日誌管線、圖片轉換和 Supavisor 連線池。光是 Logflare 就需要自己的資料庫，用的記憶體比其他服務加起來還多，而 Studio 沒有它也能運作，只是 Studio 的 **Logs** 頁面會是空的。App 透過 API 存取資料庫。要直接連到 PostgreSQL，請照**設定**的做法使用連接埠轉發。

## 開始使用

1. 在 Zeabur 開源版打開 `supabase` 服務。**概覽**顯示它的副本已就緒，閘道就啟動了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `supabase.example.com`。第一次啟動時資料庫要跑首次啟動腳本，其他服務會再晚一兩分鐘才就緒。
2. 打開網域登入 Studio。使用者是 `supabase`。密碼從 `supabase` 服務取得：打開**變數**，按 `DASHBOARD_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取：

   ```sh
   kubectl -n <namespace> get secret supabase-secrets -o jsonpath='{.data.dashboard-password}' | base64 -d
   ```

3. 取得 App 要用的 API 金鑰。在 Studio 打開**Project Settings** → **API Keys**。`anon` 金鑰給瀏覽器和 App 用。`service_role` 金鑰會略過 Row Level Security，只能放在伺服器上。不用 Studio 時，用 kubectl 從閘道讀取：

   ```sh
   kubectl -n <namespace> exec deploy/supabase -- cat /keys/anon-key
   kubectl -n <namespace> exec deploy/supabase -- cat /keys/service-role-key
   ```

   Supabase 用戶端函式庫的網址填 `https://<你的網域>`，金鑰填 `anon` 金鑰。

4. 機密變數 `supabase-secrets` 存放範本產生的所有密碼和金鑰。`jwt-secret` 用來簽發 API 金鑰和使用者登入階段。`postgres-password` 是資料庫角色的密碼。`secret-key-base`、`realtime-db-enc-key` 和 `release-cookie` 屬於 Realtime，`pg-meta-crypto-key` 屬於 postgres-meta，`s3-access-key-id` 和 `s3-access-key-secret` 屬於 Storage 的 S3 端點。請把 `jwt-secret` 和 `postgres-password` 另外存一份在安全的地方。

## 設定

### 開啟 Row Level Security

`public` schema 裡的每張資料表都能用公開的 `anon` 金鑰透過 API 存取。請替每張資料表開啟 Row Level Security，並寫好規則，限定誰可以讀寫哪些資料列。Studio 的資料表編輯器預設會替新資料表開啟它。詳見 Supabase 文件的 [Row Level Security](https://supabase.com/docs/guides/database/postgres/row-level-security)。

### 寄送註冊信

Email 註冊是開著的，但沒有設定郵件伺服器，所以 Supabase 寄不出確認信，新使用者沒辦法確認信箱。在 `supabase-auth` 服務打開**變數**，按**編輯**，加上 `GOTRUE_SMTP_HOST`、`GOTRUE_SMTP_PORT`、`GOTRUE_SMTP_USER`、`GOTRUE_SMTP_PASS`、`GOTRUE_SMTP_ADMIN_EMAIL` 和 `GOTRUE_SMTP_SENDER_NAME`。按**儲存**並確認，服務會自動重新啟動。想關閉註冊，就把 `GOTRUE_DISABLE_SIGNUP` 設成 `true`。詳見 Supabase 文件的 [Configuring SMTP](https://supabase.com/docs/guides/self-hosting/docker#configuring-an-email-server)。

### 更換 Studio 密碼

在 `supabase` 服務打開**變數**，按**編輯**，再按 `DASHBOARD_PASSWORD` 下方的**到機密變數修改**。填入新的 `dashboard-password`，按**加入變更**，再按**儲存**。在跳出的視窗按**儲存值**，然後按 `supabase` 服務頁上方的**重新啟動**。

### 更換 JWT secret

更換 `jwt-secret` 會改變 `anon` 和 `service_role` 金鑰，並登出所有使用者。在 `supabase-secrets` 替 `jwt-secret` 輸入新的值，再重新啟動 `supabase-auth`、`supabase-rest`、`supabase-realtime`、`supabase-storage`、`supabase-studio` 和 `supabase`，然後把新的 `anon` 金鑰換到你的 App。長度至少 32 個字元。

### 連到 PostgreSQL

資料庫沒有公開的連接埠。用 kubectl 把它轉發到你的電腦，再以 `postgres` 和 `postgres-password` 連線：

```sh
kubectl -n <namespace> port-forward svc/supabase-db 5432:5432
psql 'postgres://postgres@127.0.0.1:5432/postgres'
```

### 備份與還原

- 磁碟區 `supabase-db`（`/var/lib/postgresql`）：PostgreSQL 資料和 `/var/lib/postgresql/config` 下的自訂設定。
- 磁碟區 `supabase-storage`（`/var/lib/storage`）：上傳的檔案。`STORAGE_BACKEND` 是 `file`，不用備份 `GLOBAL_S3_BUCKET`。
- 磁碟區 `supabase-studio`（`/app/snippets`）：已儲存的 SQL 片段。
- Secret `supabase-secrets`：驗證權杖需要 `jwt-secret`。請保留 `realtime-db-enc-key`、`secret-key-base` 和 `pg-meta-crypto-key`，讓 Realtime 和 Postgres Meta 能讀到受保護的資料。

備份期間先停止 Supabase，讓檔案和資料庫的內容一致：

1. 到 `supabase-storage` 和 `supabase-studio` 的**設定** → **備份**，分別為兩個磁碟按**備份這個磁碟**。這要先裝 K8up，設定一次就好。詳見[設定磁碟備份](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/volumes/#設定磁碟備份)。
2. 暫停用戶端連線，讓 `supabase-db` 繼續執行。執行 `kubectl -n <namespace> scale deployment supabase supabase-auth supabase-rest supabase-realtime supabase-storage supabase-meta supabase-studio --replicas=0`。也可以到這些服務的**設定** → **副本與資源**，分別把**副本數**設為 0。等服務都停止後再繼續。
3. 另存自訂設定。請勿直接複製執行中的 PostgreSQL 資料目錄。這個 PostgreSQL 以 Deployment 執行，沒有資料庫的**備份**分頁。照上面的做法轉發連接埠，再執行 `pg_dump 'postgres://postgres@127.0.0.1:5432/postgres' --format=custom --file=supabase.dump`。把傾印檔存在叢集外。其他資料庫和角色也要另外備份。
4. 分別在兩個磁碟旁按**立即備份**。檢查並套用變更。等兩個磁碟都顯示**成功**。
5. 全部備份完成後，把各服務的**副本數**調回 1。

在新環境備妥相同的角色和擴充套件，把資料還原到空資料庫後再啟動其他服務。

要在同一個專案還原，先用 `pg_restore` 還原資料庫，再到**備份**還原兩個磁碟。在另一個專案重新安裝時，不會列出這些磁碟備份。要把磁碟還原到新專案，需要原本專案的機密變數 `supabase-storage-backup` 和 `supabase-studio-backup`。裡面有 S3 金鑰和備份密碼，刪除原本的專案之前請先另存一份。接著照 [K8up 的還原說明](https://docs.k8up.io/k8up/2.16/how-tos/restore.html)操作。詳見 Supabase 文件的 [Backup and restore](https://supabase.com/docs/guides/self-hosting/docker#backups)。

還原後登入，核對一筆資料、一個上傳檔和一段 SQL。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

### 資料、刪除與回復

你的資料放在三個磁碟區上：`supabase-db` 放資料庫，`supabase-storage` 放上傳的檔案，`supabase-studio` 放 Studio 儲存的 SQL 片段。刪除範本會一併刪除這些磁碟區和上面所有的資料，請先備份。把映像檔換回舊版不會復原新版跑過的資料庫遷移。要回到舊版，請還原更新前做的備份。

## 疑難排解

### Studio 或 API 顯示 502 或打不開

在 Zeabur 開源版打開該服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。先從 `supabase-db` 看起，其他服務會等它，在它就緒前不斷重新啟動。如果**部署紀錄**的**事件**顯示 `OOMKilled`，就到**設定** → **運算資源**調高**記憶體上限**。如果網域或憑證一直在等待中，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### API 回應 401 Invalid JWT

App 送出的金鑰是用另一個 `jwt-secret` 簽的，通常發生在更換它或重新安裝之後。照**開始使用**的做法取得目前的 `anon` 金鑰。如果你更換過 `jwt-secret`，請確認**更換 JWT secret** 列出的服務都重新啟動過。

### Studio 的 Logs 頁面是空的

範本沒有包含 Logflare 分析服務，所以 Studio 沒有日誌可以顯示。請在 Zeabur 開源版各服務的**日誌**分頁查看。
