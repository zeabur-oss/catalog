## 簡介

[GlitchTip](https://glitchtip.com/) 收集應用程式的錯誤。它使用 Sentry 的 SDK，已經接好 Sentry 的應用程式只要換一個位址。相同的錯誤會合成一個問題，也能看到較慢的請求，還能檢查網站是否正常。

這個範本在你的網域後面執行一個 GlitchTip，附有自己的 PostgreSQL 資料庫，由 CloudNativePG Operator 管理，在專案裡顯示為 `glitchtip-db`。管理員帳號一開始就有，外人不能註冊。

## 開始使用

1. 在 Zeabur 開源版打開 `glitchtip` 服務。**概覽**顯示副本已就緒，GlitchTip 就可以使用了。第一次啟動要等資料庫準備好，大約一到兩分鐘。網域在**網路**分頁的**公開網域**。
2. 取得管理員的密碼。打開**變數**分頁，按 `ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `glitchtip-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret glitchtip-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 打開網域，用安裝時填的 Email 和這個密碼登入。
4. 建立組織，名稱可以用公司名稱，再到 **Projects** 建立專案。按 **New team** 替專案建立團隊，並選擇應用程式的平台。接著 GlitchTip 會顯示應用程式要用的位址，也就是 DSN：

   ```
   https://<key>@glitchtip.example.com/1
   ```

5. 把 DSN 交給應用程式的 Sentry SDK。以 Node.js 為例：

   ```sh
   npm install @sentry/node
   ```

   ```js
   const Sentry = require("@sentry/node");

   Sentry.init({ dsn: process.env.SENTRY_DSN });
   Sentry.captureException(new Error("Hello from my app"));
   ```

   在應用程式的變數裡，把 `SENTRY_DSN` 設成這個 DSN。幾秒後就能在 **Issues** 看到這個錯誤。

其他語言請看 [SDK 文件](https://glitchtip.com/sdkdocs)。

## 設定

### 用 Email 收到通知

設定寄信伺服器之前，GlitchTip 不會寄信。打開 `glitchtip` 服務的**變數**分頁，加入這些變數，值換成寄信服務給你的資料：

```sh
EMAIL_HOST=smtp.example.com
EMAIL_PORT=587
EMAIL_USE_TLS=true
EMAIL_HOST_USER=your-user
EMAIL_HOST_PASSWORD=your-password
DEFAULT_FROM_EMAIL=glitchtip@example.com
```

使用連接埠 465 時，把 `EMAIL_USE_TLS=true` 換成 `EMAIL_USE_SSL=true`。接著到專案的設定新增通知。

### 新增其他人

註冊是關閉的，所以要先建立帳號。打開網域的 `/admin/`，按 **Users** 旁的 **Add**，填入 Email 和密碼。再按 **Organization users** 旁的 **Add**，選擇使用者、你的組織和角色。對方馬上就能登入。

### 調整事件保留多久

GlitchTip 會在 90 天後刪除事件。要修改，加入變數 `GLITCHTIP_RETENTION_DAYS`，例如 `30`。

### 備份與還原

- `glitchtip-db`：`glitchtip` 資料庫存放專案、議題、待辦工作和快取。
- 磁碟區 `glitchtip-uploads`（`/code/uploads`）：上傳的檔案。
- Secret `glitchtip-secrets`：換掉 `secret-key` 後，原有的簽章會失效。

資料庫還原好再啟動 `glitchtip`，以免初始化時在空資料庫建立管理員。

還原後用原帳號登入專案，打開舊議題和上傳過的檔案。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### GlitchTip 收不到錯誤

確認應用程式的 DSN 跟專案設定裡的一樣，而且位址是你的網域。從執行應用程式的機器打開 `https://<你的網域>/_health/`，應該會看到 `ok`。執行完就結束的程式要等 SDK 送完，例如 `await Sentry.flush(2000)`。

### 安裝後一直沒有就緒

GlitchTip 會等資料庫準備好。打開專案裡的 `glitchtip-db`，確認**概覽**顯示已就緒。

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `glitchtip` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。
