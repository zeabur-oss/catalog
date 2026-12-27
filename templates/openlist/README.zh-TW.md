## 簡介

[OpenList](https://github.com/OpenListTeam/OpenList) 把多個儲存服務的檔案列在同一個網頁裡，也能透過 WebDAV 提供。這個範本使用一體式映像檔，內含 FFmpeg 和 Aria2。

這個範本在你的網域後面跑一個 OpenList。管理員密碼和 Aria2 密碼都在部署時自動產生。

## 開始使用

1. 在 Zeabur 開源版打開 `openlist` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，也就是你在安裝表單填的網域。
2. 用 `admin` 登入。打開**變數**，按 `OPENLIST_ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `openlist-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret openlist-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

   OpenList 每次重新啟動都會重設一次這個密碼，所以在網頁裡改的密碼會失效。要改密碼，請改機密變數再重新啟動（見「設定」）。
3. 要用離線下載時，Aria2 權杖在同一個機密變數的 `aria2-password`。在**變數**分頁的名稱是 `ARIA2_RPC_SECRET`。用 kubectl 讀取：

   ```sh
   kubectl -n <namespace> get secret openlist-secrets -o jsonpath='{.data.aria2-password}' | base64 -d
   ```

   在 Aria2 設定裡，端點填 `http://127.0.0.1:6800/jsonrpc`，權杖填這個值。

## 設定

### 更改管理員密碼

在服務的**變數**分頁按**編輯**，再按 `OPENLIST_ADMIN_PASSWORD` 下方的**到機密變數修改**。填入新的 `admin-password`，按**加入變更**，再按**儲存**。在跳出的視窗按**一併重新啟動**，然後套用變更。

### 使用離線下載

開啟管理頁面，進入設定，再進入其他，設好暫存資料夾。接著填入「開始使用」取得的 Aria2 端點和權杖。詳見 [Offline download](https://doc.oplist.org/guide/advanced/offline-download)。

### 用密碼保護資料夾

為路徑新增一筆 meta 記錄，並設定密碼。密碼要涵蓋子資料夾時，勾選密碼後面的 Apply to sub folder。透過 WebDAV 存取時，這個密碼不會生效。詳見 [Meta](https://doc.oplist.org/guide/advanced/meta)。

### 備份與還原

- 磁碟區 `openlist-data`（`/opt/openlist/data`）：SQLite 裡的設定和憑證、`downloads` 和 `aria2/session`。
- Secret `openlist-secrets`：每次啟動都會套用 `admin-password`。連線到 Aria2 要用 `aria2-password`。

遠端檔案請向各供應商另外備份。先停掉 `openlist` 才不會複製到寫入一半的 SQLite。

還原後先別恢復下載，請從還原的儲存空間開啟舊檔案。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `openlist` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本一直重新啟動時，打開**部署紀錄**，切到**事件**。如果事件寫著 `OOMKilled`，到**設定** → **運算資源**調高**記憶體上限**。詳見[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

網域或憑證一直停在等待中時，看[加上公開網域與 HTTPS](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)的「遇到問題」。
