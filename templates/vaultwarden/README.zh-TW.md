## 簡介

[Vaultwarden](https://github.com/dani-garcia/vaultwarden) 是密碼管理器，可以搭配 Bitwarden 的應用程式和瀏覽器擴充功能使用。

這個範本在你的網域後面跑一個 Vaultwarden 伺服器。註冊功能是關閉的，由管理員在管理頁面逐一邀請使用者。管理頁面需要權杖，權杖在部署時自動產生。

## 開始使用

1. 在 Zeabur 開源版打開 `vaultwarden` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，也就是你在安裝表單填的網域。
2. 取得管理員權杖。打開**變數**，按 `ADMIN_TOKEN` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `vaultwarden-secrets` 的 `admin-token`：

   ```sh
   kubectl -n <namespace> get secret vaultwarden-secrets -o jsonpath='{.data.admin-token}' | base64 -d
   ```

3. 開啟 `https://<你的網域>/admin`，輸入權杖。
4. 在管理頁面填入受邀者的 Email。範本沒有設定 SMTP 伺服器，請自行把註冊網址傳給對方。
5. 受邀的人開啟 `https://<你的網域>`，用受邀的 Email 註冊。之後在 Bitwarden 的應用程式裡，把你的網域當成伺服器位址登入。

## 設定

### 更換管理員權杖

在服務的**變數**分頁按**編輯**，再按 `ADMIN_TOKEN` 下方的**到機密變數修改**。填入新的 `admin-token`，按**加入變更**，再按**儲存**。在跳出的視窗按**一併重新啟動**，然後套用變更。這個權杖就是管理頁面的密碼。如果你在管理頁面儲存過設定，權杖也會一起存下來，並取代機密變數裡的值。這時請改在管理頁面修改 **Admin token/Argon2 PHC**。詳見 [Enabling admin page](https://github.com/dani-garcia/vaultwarden/wiki/Enabling-admin-page)。

### 關閉管理頁面

在服務的**變數**分頁移除 `ADMIN_TOKEN`，然後套用變更。如果你沒有在管理頁面儲存過設定，頁面這時就關閉了。

如果儲存過，權杖也會留在 `/data/config.json`，頁面還是開著。請按服務頁上方的**終端機**，用這個指令清空權杖，再按**重新啟動**：

```sh
sed -i 's/"admin_token": *"[^"]*"/"admin_token": ""/' /data/config.json
```

### 備份與還原

- 磁碟區 `vaultwarden-data`（`/data`）：保險庫資料庫、附件、金鑰和既有的 `config.json`。請加密備份。
- Secret `vaultwarden-secrets`：管理頁要用 `admin-token`，若 `config.json` 另有設定則以檔案為準。這個權杖無法解鎖保險庫。

先停掉 `vaultwarden`，以免複製時 SQLite 還在寫入。

還原後用測試帳號的主密碼解鎖一個舊項目。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `vaultwarden` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本一直重新啟動時，打開**部署紀錄**，切到**事件**。如果事件寫著 `OOMKilled`，到**設定** → **運算資源**調高**記憶體上限**。詳見[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

網域或憑證一直停在等待中時，看[加上公開網域與 HTTPS](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)的「遇到問題」。

### 管理頁面又要求輸入權杖

管理員工作階段預設只有 20 分鐘，請重新輸入權杖。詳見 [Enabling admin page](https://github.com/dani-garcia/vaultwarden/wiki/Enabling-admin-page)。

### 受邀的人沒有收到信

這個範本沒有設定 SMTP 伺服器，所以 Vaultwarden 不會寄信。請自己通知每位使用者，他們可以用受邀的 Email 註冊。
