## 簡介

[Gitea](https://about.gitea.com/) 是 Git 代管服務，提供儲存庫、議題和合併請求。這個範本在你的網域後面跑 Gitea，儲存庫放在磁碟區，搭配 PostgreSQL 資料庫。

公開註冊已關閉，SSH 也關閉了。大家用 HTTPS 使用 Gitea。

## 開始使用

1. 在 Zeabur 開源版打開 `gitea` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，例如 `git.example.com`。不會出現安裝精靈。
2. 第一次啟動時會建立管理員 `gitea_admin`。取得它的密碼。打開**變數**，按 `ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `gitea-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret gitea-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 用 `gitea_admin` 和這組密碼登入，並在 Gitea 裡更改密碼。Gitea 只在第一次啟動時讀取這個機密，之後再改機密不會生效。

`gitea-secrets` 裡其他的欄位（`secret-key`、`internal-token`、`jwt-secret` 和 `lfs-jwt-secret`）是 Gitea 自己使用。`secret-key` 要在整個資料庫的使用期間保留，因為 Gitea 用它加密雙因素驗證密鑰等已儲存的認證資訊。

## 設定

### 建立使用者

註冊已關閉，其他使用者由管理員建立。開啟 Site Administration，再開啟 User Accounts。詳見 Gitea 的 [FAQ](https://docs.gitea.com/help/faq)。

### 用存取權杖透過 HTTPS 推送

在 Settings > Applications 建立存取權杖，也可以直接開啟 `https://git.example.com/user/settings/applications`。給它需要的權限，並在 Gitea 顯示時複製下來，因為 Gitea 只顯示一次。Git 要求密碼時，把權杖當作密碼輸入：

```sh
git clone https://git.example.com/<使用者>/<儲存庫>.git
```

詳見 [API Usage](https://docs.gitea.com/development/api-usage)。

### 備份與還原

- `gitea-db`：帳號、議題和設定。
- 磁碟區 `gitea-data`（`/var/lib/gitea`）：Git 儲存庫、LFS 物件和附件。
- Secret `gitea-secrets`：少了 `secret-key` 就無法解開已加密的機密資料。

先暫停推送和鏡像同步。執行中複製的儲存庫可能和資料庫紀錄對不起來。想把資料庫和儲存庫存成一個 ZIP，請停掉伺服器，照 [Gitea 的 `gitea dump` 說明](https://docs.gitea.com/administration/backup-and-restore)操作。

想另存 `/var/lib/gitea`，趁 `gitea` 還在執行時從**檔案**分頁下載。資料夾太大時可改用 kubectl。

```sh
kubectl -n <namespace> get pods
kubectl -n <namespace> cp <replica>:/var/lib/gitea ./gitea-data
```

還原後複製一個儲存庫，核對舊提交、LFS 檔案和議題。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 用 SSH 複製儲存庫失敗

這個範本關閉了 SSH。請使用儲存庫的 HTTPS 複製網址。詳見 [Config Cheat Sheet](https://docs.gitea.com/administration/config-cheat-sheet)。

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `gitea` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

不用 Zeabur 開源版時，用 `kubectl -n <namespace> logs deployment/gitea` 看日誌，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 看事件。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。
