## 簡介

[Memos](https://usememos.com/) 是記短筆記的筆記服務，有標籤、搜尋和 API。你的筆記存在自己的伺服器上。

這個範本在你的網域後面跑一個 Memos。資料用 SQLite 存在 10 GiB 的磁碟區。公開註冊已關閉，第一次啟動時會建好名為 `admin` 的管理員帳號。

## 開始使用

1. 在 Zeabur 開源版打開 `memos` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `memos.example.com`。
2. 以 `admin` 登入。密碼從 `memos` 服務取得：打開**變數**，按 `ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `memos-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret memos-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 登入後在 Memos 裡改密碼。Memos 只在建立帳號時讀取這個機密，之後改機密不會改變密碼。
4. 註冊功能已關閉，其他帳號由 `admin` 在 Memos 的設定裡建立。

## 設定

### 建立個人存取權杖

在 Memos 的使用者設定裡建立權杖，再當作 Bearer 權杖送出。權杖以 `memos_pat_` 開頭，Memos 只會顯示一次。每個應用程式各用一個權杖，要撤銷時才不會影響其他應用程式。

```sh
curl -H "Authorization: Bearer memos_pat_..." https://memos.example.com/api/memos
```

詳見 Memos 文件的 [API Access](https://usememos.com/docs/integrations/api-access)。

### 備份與還原

- 磁碟區 `memos-data`（`/var/opt/memos`）：筆記、標籤和附件。要保留整個 SQLite 目錄。
- Secret `memos-secrets`：`admin-password` 是初始密碼。改過密碼後，請另存目前的管理員密碼。

先停掉 `memos`，以免複製時 SQLite 仍在寫入。

還原後登入，核對一則舊筆記和標籤。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `memos` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 設定是唯讀的，或無法儲存

設定檔宣告的每一組設定，Memos 都會在介面和 API 裡設為唯讀。範本在 ConfigMap `memos-config` 裡宣告了一般設定（General），其中包含註冊規則和自訂的個人檔案。Memos 把檔案當成整組設定，沒有寫的欄位會回到預設值。要修改這些設定，請打開專案的**物件**頁面，打開 ConfigMap `memos-config`，切換到 YAML 檢視，按**編輯**修改，檢查後套用。Memos 在啟動時讀取這個檔案，所以要按 `memos` 服務頁上方的**重新啟動**。

詳見 Memos 文件的 [Declarative configuration](https://usememos.com/docs/configuration/declarative-configuration)。

### 登入失敗

Memos 的使用者名稱區分大小寫，請輸入小寫的 `admin`。詳見 Memos 文件的 [Troubleshooting](https://usememos.com/docs/troubleshooting)。
