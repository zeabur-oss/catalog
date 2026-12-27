## 簡介

[LangBot](https://github.com/langbot-app/LangBot) 是以大型語言模型驅動聊天機器人的平台。它把一個機器人接到 Telegram、Discord、Slack、飛書、釘釘、企業微信、QQ、LINE 等通訊平台，並用你設定好的模型服務商回答。

這個範本在你的網域後面跑 LangBot，另外附帶一個執行外掛的服務。管理員帳號會在第一次啟動時替你建好，所以不會出現設定頁面。

## 開始使用

1. 在 Zeabur 開源版打開 `langbot` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `langbot.example.com`。
2. 用你在安裝表單填的管理員電子郵件登入。密碼是 `admin-password` 的值。值從 `langbot` 服務取得：打開**變數**，按 `ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret langbot-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 加入模型、建立流水線，再接上機器人。詳見「設定」。

機密 `langbot-secrets` 裡還有 `runtime-token`，是兩個服務之間連線用的，日常使用不需要。

## 設定

### 加入模型和機器人

登入後打開**模型**，加入模型服務商和它的 API 金鑰。接著在**流水線**選擇機器人怎麼回答，再到**機器人**接上通訊平台。各平台的做法見 [LangBot 文件](https://docs.langbot.app/)。

### 接收 Webhook

Telegram、Slack、飛書、企業微信等會主動推送訊息的平台，會呼叫你網域上的 Webhook 網址。LangBot 會在機器人的頁面顯示完整網址，開頭是 `https://<你的網域>/bots/`。

### 外掛

外掛在 `langbot-plugin-runtime` 服務裡執行。管理員可以從外掛市集或檔案安裝。外掛是第三方程式碼，只安裝你信任的外掛。

部分代理工具使用的沙箱需要存取容器執行環境，這個範本把它關閉了。

### 更改管理員密碼

LangBot 只在第一次啟動建立管理員時讀取 `admin-password`。之後改機密不會改到密碼。請登入 LangBot 後在裡面更改。

### 備份與還原

- 磁碟區 `langbot-data`（`/app/data`、`/app/plugins`）：SQLite、設定和外掛。
- 磁碟區 `langbot-plugin-runtime-data`（`/app/data/plugins`、`/app/data/plugin-runtime`）：執行環境安裝的外掛和執行檔案。
- Secret `langbot-secrets`：兩個服務的 `runtime-token` 要一致才能通訊。

完整備份前要停掉 `langbot` 和 `langbot-plugin-runtime`，以免複製途中 SQLite 還在寫入。

想另存 `/app/data`，趁 `langbot` 還在執行時從**檔案**分頁下載。資料夾太大時可改用 kubectl。

```sh
kubectl -n <namespace> get pods
kubectl -n <namespace> cp <replica>:/app/data ./langbot-data
```

還原後開啟舊機器人，檢查已安裝的外掛。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `langbot` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。管理員建好之後副本才會就緒。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 外掛載入不了

打開 `langbot-plugin-runtime` 服務，確認副本已就緒，再看兩個服務的**日誌**分頁。`langbot` 服務連不上外掛執行環境時，會在日誌記下連線錯誤。

### 機器人沒有回應

在 LangBot 打開該機器人，確認它已啟用，並使用模型可正常運作的流水線。接著看 `langbot` 服務的**日誌**分頁，找平台回傳的錯誤。
