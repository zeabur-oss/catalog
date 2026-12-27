## 簡介

[Paperless-ngx](https://docs.paperless-ngx.com/) 是文件封存系統。你上傳掃描檔和文件，它用 OCR 辨識文字，之後可以用搜尋、標籤和往來對象找回來。

這個範本在你的網域後面跑一個 Paperless-ngx，並附帶專屬的 PostgreSQL 資料庫和 Dragonfly 佇列。文件放在 20 GiB 的磁碟區。公開註冊已關閉，第一次啟動時會建好名為 `admin` 的管理員帳號。

## 開始使用

1. 在 Zeabur 開源版打開 `paperless-ngx` 服務。**概覽**顯示副本已就緒，服務就啟動好了。第一次啟動要幾分鐘。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `paperless.example.com`。
2. 以 `admin` 登入。密碼從 `paperless-ngx` 服務取得：打開**變數**，按 `PAPERLESS_ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `paperless-ngx-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret paperless-ngx-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 登入後在 Paperless-ngx 裡改密碼。Paperless-ngx 不會改已存在帳號的密碼，所以之後改機密不會改變密碼。
4. 用上傳按鈕上傳第一份文件。

同一個機密還有 `secret-key`（用來簽署工作階段）和 `redis-password`（佇列的密碼）。登入用不到它們。

## 設定

### 設定 OCR 語言

輸入項目 `ocrLanguage` 設定 Paperless-ngx 預期文件使用的語言，用 Tesseract 的代碼，例如 `eng` 或 `deu+eng`。映像檔內建英文、德文、義大利文、西班牙文和法文。其他語言要在啟動時另外安裝，範本不會這樣做。詳見 Paperless-ngx 文件的 [`PAPERLESS_OCR_LANGUAGE`](https://docs.paperless-ngx.com/configuration/#PAPERLESS_OCR_LANGUAGE)。

### 建立 API 權杖

打開使用者選單，進入 **My Profile**，建立 API 驗證權杖。把權杖放在 `Authorization` 標頭送出：

```sh
curl -H "Authorization: Token <token>" https://paperless.example.com/api/documents/
```

詳見 Paperless-ngx 文件的 [The REST API](https://docs.paperless-ngx.com/api/)。

### 備份與還原

- `paperless-ngx-db`：`paperless` 資料庫的文件紀錄和標籤。
- 磁碟區 `paperless-ngx-media`（`/usr/src/paperless/media`）：原始文件和封存版本。
- 磁碟區 `paperless-ngx-data`（`/usr/src/paperless/data`）：搜尋索引和分類模型。
- Secret `paperless-ngx-secrets`：換掉 `secret-key` 後要重新登入。

備份期間先停止 Paperless-ngx，讓檔案和資料庫的內容一致：

1. 到 `paperless-ngx` 的**設定** → **備份**，分別為兩個磁碟按**備份這個磁碟**。這要先裝 K8up，設定一次就好。詳見[設定磁碟備份](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/volumes/#設定磁碟備份)。
2. 暫停匯入，等 `paperless-ngx-dragonfly` 裡的工作做完。空佇列不用備份。
3. 停機前另存 `consume` 和 `export` 裡剩下的檔案。這兩個資料夾只供暫存。
4. 到服務的**設定** → **副本與資源**，把**副本數**設為 0，或執行 `kubectl -n <namespace> scale deployment/paperless-ngx --replicas=0`。等服務停止後再繼續。
5. 打開 `paperless-ngx-db`，按**更多** → **匯出**。
6. 分別在兩個磁碟旁按**立即備份**。檢查並套用變更。等兩個磁碟都顯示**成功**。
7. 全部備份完成後，把**副本數**調回 1。

資料庫和磁碟的排程備份在不同時間執行，內容可能對不上。詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

還原後用標籤找一份文件，分別打開原檔和封存檔。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `paperless-ngx` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 頁面顯示 Bad Request (400)

Paperless-ngx 只接受你在安裝表單填的網域名稱。請用那個網域打開網站，不要用 IP 位址或其他名稱。
