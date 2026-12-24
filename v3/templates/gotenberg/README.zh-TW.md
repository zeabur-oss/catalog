## 簡介

[Gotenberg](https://gotenberg.dev/) 是產生 PDF 的 API。應用程式把 HTML、網頁網址，或 Word、Excel、PowerPoint 檔案送過去，就會拿到 PDF。常用來製作發票、報表和文件預覽。

這個範本執行一個 Gotenberg，內含 Chromium 和 LibreOffice。它沒有網頁，由同一個專案的服務呼叫，每個請求都要帶密碼。

## 開始使用

1. 在 Zeabur 開源版打開 `gotenberg` 服務。**概覽**顯示副本已就緒，API 就可以使用了。
2. 取得密碼。打開**變數**分頁，按 `GOTENBERG_API_BASIC_AUTH_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `gotenberg-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret gotenberg-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 把位址、使用者名稱和密碼交給同一個專案的應用程式。變數名稱依應用程式而定，例如：

   ```sh
   GOTENBERG_URL=http://gotenberg:3000
   GOTENBERG_USERNAME=gotenberg
   GOTENBERG_PASSWORD=<密碼>
   ```

4. 在專案裡找一個有 `curl` 的服務，從它的終端機測試。這個指令把網頁轉成 `page.pdf`：

   ```sh
   curl -u 'gotenberg:<密碼>' http://gotenberg:3000/forms/chromium/convert/url \
     --form url=https://example.com -o page.pdf
   ```

   轉換 HTML 時，檔名要是 `index.html`。Office 文件用另一個路徑：

   ```sh
   curl -u 'gotenberg:<密碼>' http://gotenberg:3000/forms/chromium/convert/html \
     --form files=@index.html -o page.pdf
   curl -u 'gotenberg:<密碼>' http://gotenberg:3000/forms/libreoffice/convert \
     --form files=@report.docx -o report.pdf
   ```

紙張大小、邊界和頁首等選項，見 [Convert with Chromium](https://gotenberg.dev/docs/convert-with-chromium/convert-html-to-pdf) 和 [Convert with LibreOffice](https://gotenberg.dev/docs/convert-with-libreoffice/convert-to-pdf)。

## 設定

### 轉換陌生人的內容

別人可以把自己的 HTML、連結或文件送進你的應用程式時，到 `gotenberg` 服務的**變數**分頁新增這些變數，再重新啟動。Gotenberg 就會拒絕連到私有位址，例如你的其他服務：

```sh
CHROMIUM_DENY_PRIVATE_IPS=true
LIBREOFFICE_DENY_PRIVATE_IPS=true
API_DOWNLOAD_FROM_DENY_PRIVATE_IPS=true
WEBHOOK_DENY_PRIVATE_IPS=true
```

開啟後，應用程式不能再把同一個專案裡的網頁網址交給 Gotenberg，要改送 HTML。詳見 [Configuration](https://gotenberg.dev/docs/configuration)。

### 轉換大型文件

請求超過 30 秒就會中止。需要更久時，設定變數 `API_TIMEOUT`，例如 `120s`，再重新啟動服務。

## 疑難排解

### 請求回傳 401

使用者名稱或密碼沒有填，或填錯了。使用者名稱是 `gotenberg`。

### 轉換失敗或服務重新啟動

先看 `gotenberg` 服務的**日誌**分頁。**部署紀錄**的**事件**出現 `OOMKilled`，表示這份文件需要更多記憶體。到**設定** → **運算資源**調高**記憶體上限**，或減少同時轉換的文件。
