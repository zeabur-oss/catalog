## 簡介

[Meilisearch](https://www.meilisearch.com/) 是有 REST API 的搜尋引擎。你把文件送進去，它在幾毫秒內回應搜尋請求。

這個範本在你的網域後面跑一個 Meilisearch，索引存在磁碟區上。每個請求都要帶金鑰。它沒有網頁，也不用登入。

## 開始使用

1. 在 Zeabur 開源版打開 `meilisearch` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，例如 `search.example.com`。
2. 取得主金鑰。打開**變數**，按 `MEILI_MASTER_KEY` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `meilisearch-secrets` 的 `master-key`：

   ```sh
   kubectl -n <namespace> get secret meilisearch-secrets -o jsonpath='{.data.master-key}' | base64 -d
   ```

3. 對這個網域送出請求，並帶上標頭 `Authorization: Bearer <金鑰>`。例如列出 API 金鑰：

   ```sh
   curl https://search.example.com/keys -H 'Authorization: Bearer <主金鑰>'
   ```

主金鑰只用來管理 API 金鑰。給用戶端的要用搜尋金鑰。

## 設定

### 取得給用戶端的金鑰

Meilisearch 會替你建立 Default Search API Key 和 Default Admin API Key，上面的 `GET /keys` 請求可以列出它們。網頁或行動應用程式用搜尋金鑰，你的伺服器用管理金鑰新增文件。詳見 [Basic security](https://www.meilisearch.com/docs/learn/security/basic_security)。

### 建立傾印檔

傾印檔（dump）是整個實例資料的備份。用有權限的 API 金鑰建立：

```sh
curl -X POST https://search.example.com/dumps -H 'Authorization: Bearer <金鑰>'
```

Meilisearch 會把傾印檔寫到磁碟區上的 `/meili_data/dumps`。詳見 [Dumps](https://www.meilisearch.com/docs/learn/data_backup/dumps)。

### 備份與還原

- 磁碟區 `meilisearch-data`（`/meili_data`）：索引和匯出檔。請把 `/meili_data/dumps` 的檔案另存到磁碟區外。
- Secret `meilisearch-secrets`：換掉 `master-key` 會讓原本的 API 金鑰失效。

備份磁碟區前先停掉 `meilisearch`，以免複製到不完整的索引。

還原後用原來的 API 金鑰搜尋一份舊文件。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

### 更新到新版本

更新範本換成新版 Meilisearch 後，第一次啟動時會升級磁碟區上的資料庫。升級在極少數情況下會中途失敗並損壞資料庫，所以更新前先[備份](#備份與還原)。舊版打不開升級過的資料庫，要換回舊版就得還原這份備份。

## 疑難排解

### 請求回應 502 或逾時

在 Zeabur 開源版打開 `meilisearch` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 請求回傳 401

Meilisearch 會拒絕沒有有效金鑰的請求。請在 `Authorization: Bearer` 標頭帶上金鑰，並確認用的是這個實例的金鑰。詳見 [Basic security](https://www.meilisearch.com/docs/learn/security/basic_security)。
