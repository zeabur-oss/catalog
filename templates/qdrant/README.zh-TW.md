## 簡介

[Qdrant](https://qdrant.tech/) 是向量資料庫，有 REST API、gRPC API 和網頁管理介面。

這個範本在你的網域後面跑一個 Qdrant，資料存在磁碟區裡。每個請求都要帶 API 金鑰，金鑰在部署時自動產生。

## 開始使用

1. 在 Zeabur 開源版打開 `qdrant` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，也就是你在安裝表單填的網域。
2. 取得 API 金鑰。打開**變數**，按 `QDRANT__SERVICE__API_KEY` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `qdrant-secrets` 的 `api-key`：

   ```sh
   kubectl -n <namespace> get secret qdrant-secrets -o jsonpath='{.data.api-key}' | base64 -d
   ```

3. 開啟 `https://<你的網域>/dashboard`，輸入 API 金鑰。
4. 每個 REST 請求都要在 `api-key` 標頭帶上同一把金鑰：

   ```sh
   curl https://<你的網域>/collections --header 'api-key: <api-key>'
   ```

5. gRPC 連接埠（`6334`）不在網域後面。同一個專案裡的 Pod 可以用 `qdrant:6333` 連 REST，用 `qdrant:6334` 連 gRPC。

## 設定

### 連接用戶端

把 API 金鑰交給用戶端。以 Python 為例：

```python
from qdrant_client import QdrantClient

client = QdrantClient(url="https://<你的網域>:443", api_key="<api-key>")
```

詳見 Qdrant 文件的 [Security](https://qdrant.tech/documentation/security/)。

### 更換 API 金鑰

在服務的**變數**分頁按**編輯**，再按 `QDRANT__SERVICE__API_KEY` 下方的**到機密變數修改**。填入新的 `api-key`，按**加入變更**，再按**儲存**。在跳出的視窗按**一併重新啟動**，然後套用變更。所有用到舊金鑰的用戶端都要跟著更新。

### 備份與還原

- 磁碟區 `qdrant-data`（`/qdrant/data`）：`storage` 裡的集合和 `snapshots` 裡的快照。另存一份到磁碟區外。
- Secret `qdrant-secrets`：用戶端查詢集合需要 `api-key`。

暫停建立索引並停掉 `qdrant`，避免複製到不完整的索引。

還原後用原金鑰查一個已知的點，核對附帶的資料。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

### 更新到新版本

Qdrant 要逐一更新每個次版本，中間的次版本都先換到最新的修補版本，資料遷移才會完整。詳見 [Upgrading Qdrant](https://qdrant.tech/documentation/upgrades/)。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `qdrant` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本一直重新啟動時，打開**部署紀錄**，切到**事件**。如果事件寫著 `OOMKilled`，到**設定** → **運算資源**調高**記憶體上限**。詳見[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

服務變慢或一直重新連線時，也照這些步驟檢查。

網域或憑證一直停在等待中時，看[加上公開網域與 HTTPS](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)的「遇到問題」。
