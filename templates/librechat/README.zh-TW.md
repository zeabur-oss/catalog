## 簡介

[LibreChat](https://github.com/danny-avila/LibreChat) 是 AI 模型的聊天應用程式。大家登入後和模型對話，也能搜尋自己的對話。

這個範本在你的網域後面跑 LibreChat，用 MongoDB 存資料，Meilisearch 做搜尋，並以含 pgvector 的 PostgreSQL 搜尋文件。聊天和文件嵌入都使用你在安裝表單選的 OpenAI API 金鑰。

## 開始使用

1. 在 Zeabur 開源版打開 `librechat` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，例如 `chat.example.com`。
2. 範本在部署時用你在安裝表單填的管理員 Email 建立管理員帳號。取得它的密碼。打開**變數**，按 `BOOTSTRAP_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `app-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 用管理員 Email 和這組密碼登入。公開註冊已關閉，其他人無法自行註冊。之後再改機密，不會重設已有帳號的密碼。

`app-secrets` 裡其他的欄位（`mongo-password`、`jwt-secret`、`jwt-refresh-secret`、`creds-key`、`creds-iv` 和 `meili-key`）是 LibreChat 自己的服務使用。請在資料存在的期間一直保留。

## 設定

### 更換 OpenAI API 金鑰

金鑰在你安裝時選的機密變數裡，key 是 `OPENAI_API_KEY`。在 `librechat` 服務打開**變數**，按**編輯**，再按 `OPENAI_API_KEY` 下方的**到機密變數修改**。填入新的 `OPENAI_API_KEY`，按**加入變更**，再按**儲存**。在跳出的視窗按**一併重新啟動**，然後套用變更。`librechat` 和 `rag-api` 都用這把金鑰，兩個服務會一起重新啟動。

詳見 [OpenAI](https://www.librechat.ai/docs/configuration/pre_configured_ai/openai)。

### 備份與還原

- `mongodb`：使用者和對話。還原時還要用原本的 MongoDB 使用者 Secret。
- `rag-db`：文件向量。
- 磁碟區 `librechat-data`（`/app/data`、`/app/uploads`、`/app/client/public/images`、`/app/skill`）：應用程式資料、上傳檔、圖片和技能。
- 磁碟區 `data-meilisearch-0`（`/meili_data`）：搜尋索引。
- Secret `app-secrets`：已儲存的憑證要用 `creds-key` 和 `creds-iv` 解密。搜尋需要 `meili-key`。
- `providerSecret` 選用的 Secret：呼叫模型需要 `OPENAI_API_KEY`。

1. 停掉 `librechat` 和 `rag-api`。
2. 把 Meilisearch 匯出檔另存到叢集外。
3. 先停掉 `meilisearch` 再備份磁碟區，以免複製到一半索引有變動。

想另存 `/app/uploads`，趁 `librechat` 還在執行時從**檔案**分頁下載。資料夾太大時可改用 kubectl。

```sh
kubectl -n <namespace> get pods
kubectl -n <namespace> cp <replica>:/app/uploads ./librechat-uploads
```

還原後搜尋舊對話，用儲存的憑證查詢文件。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `librechat` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。服務變慢或一直重新連線時，打開**用量**分頁，出現**接近記憶體上限**就用同樣的方式調高上限。聊天正常但檔案搜尋失敗時，用同樣的方式檢查 `rag-api` 服務。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

不用 Zeabur 開源版時，用 `kubectl -n <namespace> logs deployment/librechat` 看日誌，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 看事件。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 對話或檔案搜尋失敗，出現模型服務商的錯誤

對話和文件嵌入都用你在安裝表單選的機密變數裡的 `OPENAI_API_KEY`。請求失敗時，先看 `librechat` 服務的**日誌**分頁。檔案搜尋失敗時，也看 `rag-api` 服務。再確認三件事。金鑰要有效。你選的模型要在這把金鑰的可用範圍內。你的帳號在 OpenAI 也不能超過頻率限制或額度。詳見 LibreChat 文件的 [OpenAI](https://www.librechat.ai/docs/configuration/pre_configured_ai/openai)。
