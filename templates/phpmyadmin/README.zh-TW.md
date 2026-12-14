## 簡介

[phpMyAdmin](https://www.phpmyadmin.net/) 是 MariaDB 和 MySQL 的網頁介面。你可以在瀏覽器裡瀏覽資料表、執行 SQL，以及匯入或匯出資料。

這個範本在你的網域後面跑 phpMyAdmin，並把它接到一個資料庫伺服器，預設是同一個專案裡 MariaDB 範本建立的 `mariadb` 服務。phpMyAdmin 沒有自己的帳號，你用資料庫的使用者登入。

## 開始使用

1. 先建立資料庫，例如用 MariaDB 範本。在 phpMyAdmin 的安裝表單裡，**資料庫主機**保留 `mariadb`，或填你的資料庫的服務名稱。
2. 在 Zeabur 開源版打開 `phpmyadmin` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `phpmyadmin.example.com`。
3. 用資料庫的使用者和密碼登入。MariaDB 範本的使用者是 `app`，密碼在機密 `mariadb-app` 的 `password`。在 Zeabur 開源版打開資料庫，在**連線**按密碼旁的**顯示**。不用 Zeabur 開源版時，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret mariadb-app -o jsonpath='{.data.password}' | base64 -d
   ```

   使用者 `app` 只能改資料庫 `app`。要管理整個伺服器，改用 `root` 登入，密碼在機密 `mariadb-root`。

4. 機密 `phpmyadmin-secrets` 裡的 `blowfish-secret` 是 phpMyAdmin 加密登入 cookie 的金鑰。平常用不到。改了它，所有人都要重新登入。

## 設定

### 連到另一個資料庫

phpMyAdmin 只會連到安裝表單裡的伺服器。要換一個，改 `phpmyadmin` 服務的 `PMA_HOST` 和 `PMA_PORT` 再重新啟動。在 Zeabur 開源版，到**環境變數**修改。

### 保護登入頁面

任何人打開你的網域都能嘗試登入。請使用強密碼，並用只有必要權限的使用者登入。不用 phpMyAdmin 時，把服務的副本數調成零。

### 匯入大檔案

phpMyAdmin 接受最大 64 MB 的上傳。要允許更大的檔案，把 `phpmyadmin` 服務的 `UPLOAD_LIMIT` 改成例如 `256M` 再重新啟動。大型匯入也需要更多記憶體，到**設定** → **運算資源**調高**記憶體上限**。

### 備份資料

phpMyAdmin 不保存資料，資料在資料庫裡。照資料庫範本的說明備份，或在 phpMyAdmin 用**匯出**。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `phpmyadmin` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 登入失敗

`Cannot log in to the MySQL server` 表示使用者或密碼錯誤。`mysqli::real_connect(): (HY000/2002)` 表示 phpMyAdmin 連不到伺服器。確認資料庫已就緒，且 `PMA_HOST` 和 `PMA_PORT` 跟它的服務名稱和連接埠一致。
