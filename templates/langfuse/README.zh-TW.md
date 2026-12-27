## 簡介

[Langfuse](https://langfuse.com/) 會記錄 LLM 應用程式的每個請求，讓你查看提示詞、回答、token 數、費用和花費的時間，也能管理提示詞和替回答評分。

這個範本會執行網頁介面、worker、PostgreSQL、存放追蹤紀錄的 ClickHouse、Dragonfly 佇列，以及存放檔案的 SeaweedFS。安裝完就有你的帳號、一個專案和它的 API 金鑰。

所有服務合計會預留 2.3 GiB 記憶體。沒有流量時大約使用 1.3 GiB，追蹤紀錄多或查詢量大時會更高。請使用至少有 4 GiB 記憶體的伺服器。

## 開始使用

1. 在 Zeabur 開源版打開 `langfuse` 服務。**概覽**顯示副本已就緒，Langfuse 就啟動好了。第一次啟動要建立資料表，需要一到三分鐘。網域在**網路**分頁的**公開網域**，例如 `langfuse.example.com`。
2. 取得密碼。打開**變數**，按 `LANGFUSE_INIT_USER_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `langfuse-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret langfuse-secrets -o jsonpath='{.data.password}' | base64 -d
   ```
3. 打開網域，用安裝時填的 Email 和這個密碼登入。專案 **My project** 已經建好。
4. 取得專案的 API 金鑰。這段指令會印出應用程式要用的變數。應用程式在同一個 Zeabur 專案時，位址用 `http://langfuse:3000`，在其他地方時用你的網域：

   ```sh
   key() { kubectl -n <namespace> get secret langfuse-secrets -o jsonpath="{.data.$1}" | base64 -d; }
   echo "LANGFUSE_PUBLIC_KEY=pk-lf-$(key public-key)"
   echo "LANGFUSE_SECRET_KEY=sk-lf-$(key secret-key)"
   echo "LANGFUSE_BASE_URL=https://langfuse.example.com"
   ```

   沒有 kubectl 時，在 Langfuse 專案打開 **Settings** → **API Keys**，建立一組新的金鑰。

   其他密碼也是範本產生的，放在 `langfuse-secrets`，佇列的密碼在 `langfuse-queue`，平常用不到。
5. 送出第一筆追蹤紀錄。設好這三個變數，執行 `pip install langfuse`，再執行這段程式：

   ```python
   from langfuse import get_client

   langfuse = get_client()
   with langfuse.start_as_current_observation(as_type="generation", name="hello", model="gpt-5") as generation:
       generation.update(input="Hello?", output="Hi there!", usage_details={"input": 5, "output": 3})
   langfuse.flush()
   ```

   幾秒後就能在 **Tracing** 看到這筆紀錄。

OpenAI SDK、LangChain、LiteLLM 等工具的接法見 [Langfuse 的整合清單](https://langfuse.com/integrations)。

## 設定

### 新增成員

訪客不能自己註冊。要讓同事加入：

1. 在 Langfuse 打開組織的 **Settings** → **Members**，按 **Add new member**，填入對方的 Email。
2. 在 Zeabur 開源版打開 `langfuse` 的**變數**分頁，把 `AUTH_DISABLE_SIGNUP` 改成 `false`。服務重新就緒後，請對方打開 `https://<你的網域>/auth/sign-up`，用同一個 Email 註冊。
3. 把 `AUTH_DISABLE_SIGNUP` 改回 `true`。

### 寄送 Email

修改密碼和寄出邀請都需要郵件伺服器。在 `langfuse` 和 `langfuse-worker` 都加上這些變數：

```dotenv
SMTP_CONNECTION_URL=smtp://user:password@smtp.example.com:587
EMAIL_FROM_ADDRESS=langfuse@example.com
```

### 更換網域

檔案會從網域的 `/langfuse-files` 路徑上傳和下載。更換網域後，請在 `langfuse` 和 `langfuse-worker` 都修改變數 `DOMAIN`，並在新網域保留這個路徑。

### 企業版功能

Langfuse 採用 MIT 授權，但 `ee` 目錄有[自己的授權條款](https://github.com/langfuse/langfuse/blob/main/ee/LICENSE)。稽核紀錄等功能需要授權金鑰，詳見 Langfuse 文件的 [Enterprise license key](https://langfuse.com/self-hosting/license-key)。

### 備份與還原

- `langfuse-db`：帳號、專案和提示詞。
- 磁碟區 `langfuse-clickhouse-data`（`/var/lib/clickhouse`）：追蹤資料。
- 磁碟區 `langfuse-s3-data`（`/data`）：下列兩個儲存貯體。
- `langfuse-events`：事件檔案，對應 `LANGFUSE_S3_EVENT_UPLOAD_BUCKET`。
- `langfuse-files`：媒體和批次匯出檔，對應 `LANGFUSE_S3_MEDIA_UPLOAD_BUCKET` 和 `LANGFUSE_S3_BATCH_EXPORT_BUCKET`。
- Secret `langfuse-secrets`：少了 `encryption-key` 就讀不到供應商金鑰。驗證原有 API 金鑰還需要 `salt`。
- Secret `langfuse-queue`：背景工作程式需要 `password` 才能連到佇列。

1. 暫停接收事件，停掉 `langfuse`。
2. 等 `langfuse-worker` 處理完 `langfuse-dragonfly` 的工作。空佇列可以略過。
3. 停掉 `langfuse-worker`。
4. 備份磁碟區前先停掉 `langfuse-clickhouse` 和 `langfuse-s3`。
5. 等這兩個服務的資料都還原後，再啟動 worker。

還原後到原專案找一筆追蹤紀錄，打開附帶的媒體。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### Langfuse 一直沒有就緒

在 Zeabur 開源版打開 `langfuse` 服務，看**日誌**分頁。Langfuse 會先等資料庫、ClickHouse、佇列和檔案儲存空間啟動，所以也要確認這些服務都已就緒。副本一直在等待時，打開**部署紀錄**，切到**事件**。出現 `Insufficient memory` 代表伺服器剩下的記憶體不到 2.3 GiB。出現 `OOMKilled` 時，到**設定** → **運算資源**調高**記憶體上限**。

不用 Zeabur 開源版時，用 `kubectl -n <namespace> logs deployment/langfuse --all-containers` 看日誌。

### 看不到追蹤紀錄

先檢查金鑰和位址。應用程式的日誌出現 `401`，代表金鑰不對。再看 `langfuse-worker` 的**日誌**分頁，追蹤紀錄由它寫進 ClickHouse。執行時間很短的程式，結束前要呼叫 `langfuse.flush()`。
