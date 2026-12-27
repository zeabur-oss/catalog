## 簡介

[Mailpit](https://mailpit.axllent.org/) 是測試用的收件匣。應用程式把信寄給 Mailpit，不寄給真正的郵件伺服器，你在網頁上看信。開發和測試環境用它，測試信就不會寄到真人手上。

這個範本跑一個 Mailpit。網頁在你的網域後面，要用密碼登入。SMTP 伺服器只給同一個專案的服務使用。Mailpit 不會把信轉寄出去。

## 開始使用

1. 在 Zeabur 開源版打開 `mailpit` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，例如 `mailpit.example.com`。
2. 取得密碼。打開**變數**分頁，按 `UI_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `mailpit-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret mailpit-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 打開網域，瀏覽器會問使用者名稱和密碼。使用者名稱填 `admin`，密碼填上一步拿到的值。
4. 把同一個專案的應用程式接到 Mailpit。不用使用者名稱、密碼和 TLS。每個應用程式的變數名稱不同，例如：

   ```sh
   SMTP_HOST=mailpit
   SMTP_PORT=1025
   SMTP_SECURE=false
   ```

5. 讓應用程式寄一封信到任何地址，例如 `test@example.com`，信會立刻出現在網頁上。

## 設定

### 在自動化測試裡讀信

測試程式可以用 API 讀信，使用者名稱和密碼跟網頁相同：

```sh
curl -u 'admin:<密碼>' https://mailpit.example.com/api/v1/messages
```

詳見 [API 文件](https://mailpit.axllent.org/docs/api-v1/)。

### 保留更多信

Mailpit 保留最新的 500 封信。要保留更多，到 `mailpit` 服務的**變數**分頁修改 `MP_MAX_MESSAGES`，再重新啟動。信存在 2 GiB 的磁碟區，重新啟動後還在。詳見 [Runtime options](https://mailpit.axllent.org/docs/configuration/runtime-options/)。

### 備份與還原

- 磁碟區 `mailpit-data`（`/data`）：SQLite 信箱 `mailpit.db` 和同目錄的相關檔案。
- Secret `mailpit-secrets`：網頁信箱和 API 都要用 `password` 登入。

先暫停 SMTP 用戶端並停掉 Mailpit，避免 SQLite 在複製時寫入。

還原後開一封舊信，比對主旨和內文。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 應用程式寄不出信

應用程式要跟 Mailpit 在同一個專案。確認主機是 `mailpit`、連接埠是 `1025`，並且關閉 TLS 和 STARTTLS，也沒有填使用者名稱。

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `mailpit` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。
