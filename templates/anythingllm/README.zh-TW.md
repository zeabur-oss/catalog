## 簡介

[AnythingLLM](https://anythingllm.com/) 是和你的文件對話、執行 AI 代理程式的應用程式。模型服務商和向量資料庫由你選。不做任何更動時，向量存在內建的 LanceDB。

這個範本在你的網域後面跑一個 AnythingLLM。資料包含 SQLite、LanceDB 和你上傳的檔案，都放在 10 GiB 的磁碟區。網頁介面從第一次啟動起就要輸入自動產生的密碼。

## 開始使用

1. 在 Zeabur 開源版打開 `anythingllm` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `anythingllm.example.com`。
2. 取得密碼。在 `anythingllm` 服務打開**變數**，按 `AUTH_TOKEN` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `anythingllm-secrets` 的 `auth-token`：

   ```sh
   kubectl -n <namespace> get secret anythingllm-secrets -o jsonpath='{.data.auth-token}' | base64 -d
   ```

3. 打開網域，用這組密碼登入，再到 AnythingLLM 的設定選擇模型服務商。

## 設定

### 更改密碼

AnythingLLM 每次啟動都會從機密變數讀取密碼。要更改的話，編輯 `anythingllm-secrets` 裡的 `auth-token`，再按 `anythingllm` 服務頁面上方的**重新啟動**。在 AnythingLLM 開啟多使用者模式後，就改用帳號登入，不再用這組密碼。

### 保管加密金鑰

AnythingLLM 用 `anythingllm-secrets` 裡的 `sig-key` 和 `sig-salt`，加密它儲存的金鑰和設定。請自己留一份備份。機密不見的話，AnythingLLM 就讀不回這些內容，要重新輸入。

### 備份與還原

- 磁碟區 `anythingllm-data`（`/app/server/storage`）：SQLite、LanceDB、上傳的檔案和設定檔 `.env`。
- Secret `anythingllm-secrets`：少了 `sig-key` 或 `sig-salt`，就讀不到加密的設定和 API 金鑰。

完整備份前先停掉 `anythingllm`，以免複製到不同時間的 SQLite 資料和索引。

想另存 `/app/server/storage`，趁 `anythingllm` 還在執行時從**檔案**分頁下載。資料夾太大時可改用 kubectl。

```sh
kubectl -n <namespace> get pods
kubectl -n <namespace> cp <replica>:/app/server/storage ./anythingllm-data
```

還原後開啟舊工作區，確認能讀到供應商設定。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `anythingllm` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 服務啟動要等一下

AnythingLLM 每次啟動都會先準備資料庫，之後網頁介面才會回應。請等到**概覽**顯示副本已就緒。
