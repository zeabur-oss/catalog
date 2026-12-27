## 簡介

[Listmonk](https://listmonk.app/) 是電子報與郵件名單管理工具。你可以撰寫活動信件，寄給訂閱者名單，並追蹤開信和點擊。Listmonk 以 AGPL-3.0 授權釋出。

這個範本在你的網域後面跑一個 Listmonk，並附帶專屬的 PostgreSQL 資料庫。上傳的圖片和檔案放在 5 GiB 的磁碟區。設定資料庫時會建好名為 `admin` 的管理員帳號。

## 開始使用

1. 在 Zeabur 開源版打開 `listmonk` 服務。**概覽**顯示副本已就緒，服務就啟動好了。第一次啟動要先設定資料庫，會多等幾分鐘。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `news.example.com`。
2. 打開 `https://<你的網域>/admin`，以 `admin` 登入。密碼從 `listmonk` 服務取得：打開**變數**，按 `LISTMONK_ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `listmonk-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret listmonk-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 登入後在 Listmonk 裡改密碼。範本只在第一次建立帳號，之後改機密不會改變密碼。
4. 打開 **Settings** → **General**，把 **Root URL** 設成 `https://<你的網域>`。Listmonk 會把這個位址放進信件和訂閱頁面的連結。

## 設定

### 設定電子郵件

Listmonk 預設沒有郵件伺服器，加上之前，活動信件寄不出去。打開 **Settings** → **SMTP**，填入郵件服務商的主機和登入資料，再寄一封測試信。詳見 Listmonk 文件的 [Mail servers](https://listmonk.app/docs/configuration/#smtp)。

### 備份與還原

- `listmonk-db`：訂閱者、名單和行銷活動。
- 磁碟區 `listmonk-uploads`（`/listmonk/uploads`）：圖片和其他上傳檔案。
- Secret `listmonk-secrets`：`admin-password` 是初始密碼。改過密碼後，請另存目前的管理員密碼。

備份期間先停止 Listmonk，讓檔案和資料庫的內容一致：

1. 先暫停寄信，還原的副本也要先關閉寄送功能。
2. 到 `listmonk` 的**設定** → **備份**，按**備份這個磁碟**。這要先裝 K8up，設定一次就好。詳見[設定磁碟備份](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/volumes/#設定磁碟備份)。
3. 到服務的**設定** → **副本與資源**，把**副本數**設為 0，或執行 `kubectl -n <namespace> scale deployment/listmonk --replicas=0`。等服務停止後再繼續。
4. 打開 `listmonk-db`，按**更多** → **匯出**。
5. 在磁碟旁按**立即備份**。檢查並套用變更。等磁碟顯示**成功**。
6. 全部備份完成後，把**副本數**調回 1。

資料庫和磁碟的排程備份在不同時間執行，內容可能對不上。詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

還原後核對訂閱名單，預覽一封含圖片的信。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `listmonk` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。
