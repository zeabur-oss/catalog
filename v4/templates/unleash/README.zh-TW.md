## 簡介

[Unleash](https://www.getunleash.io/) 是功能旗標伺服器。把新功能的程式碼包在旗標裡，之後在網頁上就能對部分或全部使用者開啟或關閉，不必重新部署。

這個範本在你的網域執行 Unleash 的開源版，資料存在 PostgreSQL。安裝完成時，管理員帳號和兩組 API 權杖都已經建好。

## 開始使用

1. 在 Zeabur 開源版打開 `unleash` 服務。**概覽**顯示副本已就緒，伺服器就啟動好了。網域在**網路**分頁的**公開網域**，例如 `unleash.example.com`。
2. 取得管理員密碼。打開**變數**，按 `UNLEASH_DEFAULT_ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `unleash-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret unleash-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```
3. 打開網域並登入。**Email** 欄填 `admin`，這一欄也接受使用者名稱。
4. 按 **Create flag manually**，名稱填 `new-checkout`，再按 **Create flag**。打開這個旗標，開啟 **development** 旁的開關。
5. 取得應用程式要用的權杖。打開 `https://unleash.example.com/admin/api`，複製類型是 **BACKEND** 的那一組。權杖開頭是 `default:development.`，所以讀到的是 `development` 環境的旗標。
6. 連接同一個專案裡的應用程式。打開應用程式的**變數**，按**編輯**，把下面幾行貼到名稱欄：

   ```dotenv
   UNLEASH_URL=http://unleash:4242/api/
   UNLEASH_TOKEN=<剛才複製的權杖>
   ```

   以 Node.js 為例，先執行 `npm install unleash-client`，再讀取旗標：

   ```js
   const { startUnleash } = require('unleash-client');

   startUnleash({
     url: process.env.UNLEASH_URL,
     appName: 'my-app',
     customHeaders: { Authorization: process.env.UNLEASH_TOKEN },
   }).then((unleash) => {
     console.log(unleash.isEnabled('new-checkout'));
   });
   ```

   執行後會印出 `true`。其他語言的用法見 Unleash 文件的 [SDK overview](https://docs.getunleash.io/sdks)。

專案外的應用程式改用 `https://unleash.example.com/api/`，權杖相同。

## 設定

### 在瀏覽器裡使用旗標

瀏覽器和行動應用程式要用類型是 **FRONTEND** 的權杖，因為訪客看得到它。網址是 `https://unleash.example.com/api/frontend/`。詳見 Unleash 文件的 [Front-end API](https://docs.getunleash.io/concepts/front-end-api)。

### 用在正式環境

每個旗標在 `development` 和 `production` 各有一個開關。安裝時建立的兩組權杖只會讀 `development`。正式上線的應用程式需要另一組權杖：打開 `https://unleash.example.com/admin/api`，按 **New API token**，在 **Environment** 選 `production`。

### 修改密碼、新增成員

到 `https://unleash.example.com/profile/change-password` 修改密碼。`unleash-secrets` 裡的值只在建立帳號時使用，不會跟著改變。

要新增成員時，按上方的 **Invite**，再按 **Create invite link**。想自己指定角色，就按 **Add new user**。設定 `EMAIL_` 開頭的變數之前，Unleash 不會寄信，請自己把連結傳給對方。詳見 Unleash 文件的 [Configure Unleash](https://docs.getunleash.io/deploy/configuring-unleash#configure-an-email-server)。

### 備份資料

旗標、使用者和權杖都在 `unleash-db` 資料庫。在專案裡打開 `unleash-db`，在**備份**設定 S3 備份。想下載成檔案，按**更多** → **匯出**。詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `unleash` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。第一次啟動要等資料庫，大約一分鐘。副本沒有就緒時，打開**部署紀錄**，切到**事件**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

不用 Zeabur 開源版時，用 `kubectl -n <namespace> logs deployment/unleash` 看日誌，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 看事件。

### 應用程式一直讀到 false

先確認旗標在權杖的環境裡已經開啟，環境名稱是權杖裡 `:` 和 `.` 中間的字。SDK 每隔幾秒才查詢一次，新的值不會馬上出現。SDK 的日誌出現 401 時，表示權杖不完整或已經刪除，請到 `https://unleash.example.com/admin/api` 重新複製。
