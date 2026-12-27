## 簡介

[WordPress](https://wordpress.org/) 是網站和部落格引擎。這個範本在你的網域後面跑 WordPress，並附帶它自己的 MariaDB 資料庫。網站檔案和上傳的檔案存在磁碟區裡，資料庫則有自己的 10Gi 磁碟區。

網站已經安裝好。擁有者帳號 `admin` 已建好，管理員 Email 就是你在安裝表單填的那一個。允許上傳最大 256 MB 的檔案。

## 開始使用

1. 在 Zeabur 開源版打開 `wordpress` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，也就是你在安裝表單填的網域。
2. 在 `https://<你的網域>/wp-admin` 用 `admin` 登入。打開**變數**，按 `WORDPRESS_ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `wordpress-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret wordpress-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 資料庫是 MariaDB，在專案裡是 `mariadb` 資料庫。WordPress 連到 Service `mariadb` 的 `3306` 連接埠，資料庫是 `zeabur`，使用者是 `wordpress`，連線使用 TLS。密碼在同一個機密變數的 `database-password` 和 `database-root-password`。在**變數**分頁，第一個的名稱是 `WORDPRESS_DB_PASSWORD`。兩個都可以用 kubectl 讀取：

   ```sh
   kubectl -n <namespace> get secret wordpress-secrets -o jsonpath='{.data.database-password}' | base64 -d
   kubectl -n <namespace> get secret wordpress-secrets -o jsonpath='{.data.database-root-password}' | base64 -d
   ```

4. 同一個機密變數還有 WordPress 用來簽署登入 cookie 的金鑰和 salt：`auth-key`、`secure-auth-key`、`logged-in-key`、`nonce-key`、`auth-salt`、`secure-auth-salt`、`logged-in-salt` 和 `nonce-salt`。使用網站時用不到。要讀取時用同樣的指令，例如 `{.data.auth-key}`。

## 設定

### 更改管理員密碼

登入後，進入 Users、All Users，點你的使用者名稱。在 New Password 底下點 Generate Password，或自己輸入新密碼，再點 Update User。新密碼立刻生效。`wordpress-secrets` 裡的值只在第一次安裝時使用，所以不會跟著改變。詳見 [Reset your password](https://wordpress.org/documentation/article/reset-your-password/)。

### 選擇佈景主題和新增外掛

進入 Appearance、Themes 更換網站外觀，進入 Plugins 新增功能。詳見 [First steps with WordPress](https://wordpress.org/documentation/article/first-steps-with-wordpress/)。

### 設定頁面的網址格式

進入 Settings、Permalinks，選一種結構，再點 Save Changes。詳見 [Settings Permalinks screen](https://wordpress.org/documentation/article/settings-permalinks-screen/)。

### 備份與還原

- `mariadb`：`zeabur` 資料庫內的文章、使用者和設定。
- 磁碟區 `wordpress-data`（`/var/www/html`）：網站檔案，包含 `wp-content` 裡的上傳檔、佈景主題和外掛。
- Secret `wordpress-secrets`：連 MariaDB 要用 `database-password`。請保留 `auth-key`、`auth-salt` 等所有簽章金鑰和鹽值，否則要重新登入。
- Secret `wordpress-tls`：若沿用原憑證，HTTPS 需要成對的 `tls.crt` 和 `tls.key`。

備份期間先停止 WordPress，讓檔案和資料庫的內容一致：

1. 到 `wordpress` 的**設定** → **備份**，按**備份這個磁碟**。這要先裝 K8up，設定一次就好。詳見[設定磁碟備份](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/volumes/#設定磁碟備份)。
2. 到服務的**設定** → **副本與資源**，把**副本數**設為 0，或執行 `kubectl -n <namespace> scale deployment/wordpress --replicas=0`。等服務停止後再繼續。
3. 打開 `mariadb`，按**更多** → **匯出**。
4. 在磁碟旁按**立即備份**。檢查並套用變更。等磁碟顯示**成功**。
5. 全部備份完成後，把**副本數**調回 1。

資料庫和磁碟的排程備份在不同時間執行，內容可能對不上。詳見[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

還原後開一篇舊文章，確認圖片、佈景主題和外掛都正常。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `wordpress` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本一直重新啟動時，打開**部署紀錄**，切到**事件**。如果事件寫著 `OOMKilled`，到**設定** → **運算資源**調高**記憶體上限**。詳見[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

網域或憑證一直停在等待中時，看[加上公開網域與 HTTPS](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)的「遇到問題」。
