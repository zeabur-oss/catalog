## 簡介

[SimpleHub](https://github.com/jwy87/SimpleHub) 是管理 AI API 中轉站的儀表板，支援 New API、Veloera、DoneHub、VOAPI 等平台。它會定時檢查每個站點的餘額和模型列表、執行每日簽到，並在模型變動時寄信通知你。介面是簡體中文。

這個範本在你的網域後面跑 SimpleHub，SQLite 資料庫放在磁碟區。管理員帳號會在第一次啟動時建好，也沒有註冊功能。

## 開始使用

1. 在 Zeabur 開源版打開 `simplehub` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `simplehub.example.com`。
2. 用你在安裝表單填的管理員 Email 登入。密碼是 `admin-password` 的值。值從 `simplehub` 服務取得：打開**變數**，按 `ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret simplehub-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 加入你的中轉站。詳見「設定」。

機密 `simplehub-secrets` 裡還有簽署登入權杖的 `jwt-secret`，以及加密資料庫裡站點憑證的 `encryption-key`。日常使用不需要它們。不要更改 `encryption-key`，否則 SimpleHub 讀不到已儲存的憑證。

## 設定

### 加入站點

按新增站點的按鈕，填入站點網址、類型，以及該站點的存取權杖或 API 金鑰。把站點分類後可以一起檢查。在定時設定裡設定全域檢查時間。定時的時間預設是中國標準時間（UTC+8）。

### 寄信通知

SimpleHub 透過 [Resend](https://resend.com/) 寄信。在郵件設定填入 Resend API 金鑰和收件地址。

### 更改管理員密碼

SimpleHub 沒有更改密碼的頁面。先把 `simplehub-secrets` 的 `admin-password` 改成新值，重新啟動服務，再到 `simplehub` 服務打開終端機執行：

```sh
node -e 'const b=require("bcryptjs");const{PrismaClient}=require("@prisma/client");const p=new PrismaClient();b.hash(process.env.ADMIN_PASSWORD,10).then(h=>p.user.update({where:{email:process.env.ADMIN_EMAIL},data:{passwordHash:h}})).then(()=>console.log("updated")).finally(()=>p.$disconnect())'
```

指令會印出 `updated`。

### 備份與還原

- 磁碟區 `simplehub-data`（`/app/data`）：存放網站和憑證的 SQLite 資料庫 `db.sqlite`。
- Secret `simplehub-secrets`：沒有 `encryption-key` 就無法解密網站憑證。

想多留一份，可趁 `simplehub` 執行時從**檔案**下載 `/app/data`。複製時 SQLite 可能還在寫入，完整備份請先停機。

還原後用已儲存的網站憑證連線到測試端點。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `simplehub` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 無法登入

帳號只會在第一次啟動時，用當時的 Email 和密碼建立。之後改過 `admin-password` 的話，請執行「更改管理員密碼」裡的指令。

### 站點檢查失敗

打開站點，查看上次檢查的請求詳情和錯誤。確認網址、站點類型和權杖。站點只能透過代理連線時，在站點上設定代理。
