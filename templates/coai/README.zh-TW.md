## 簡介

[CoAI](https://github.com/coaidev/coai)（原名 ChatNio）是把多家模型服務商放在同一個介面後面的聊天網站。管理員把服務商加成管道，設定價格和額度，也能發給使用者各自的 API 金鑰。

這個範本在你的網域後面跑 CoAI，搭配 MySQL 資料庫和 Dragonfly 快取。網站啟動之前，root 帳號就已設好自動產生的密碼，註冊也已關閉。

## 開始使用

1. 在 Zeabur 開源版打開 `coai` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `coai.example.com`。
2. 以 `root` 登入。密碼是 `root-password` 的值。值從 `coai` 服務取得：打開**變數**，按 `ROOT_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret coai-secrets -o jsonpath='{.data.root-password}' | base64 -d
   ```

3. 打開後台管理，替每家模型服務商加入管道。詳見「設定」。

機密 `coai-secrets` 裡還有簽署登入權杖的 `secret`，以及 Dragonfly 快取的密碼 `redis-password`。機密 `coai-mysql-app` 裡的 `password` 是 MySQL 使用者 `coai` 的密碼。日常使用不需要它們。

## 設定

### 加入模型服務商

以 `root` 登入，打開**後台管理** → **管道設定**。用服務商的 API 金鑰和它提供的模型新增管道。各服務商的設定方式請看 [CoAI 文件](https://coai.dev/docs)。

### 開放使用者註冊

範本關閉了註冊，所以只有 root 建立的帳號能登入。要開放註冊，到**後台管理** → **系統設定** → **網站設定**關掉**暫停註冊**。想寄驗證信，也要在同一頁填好 **SMTP 發信設定**。

### 更改 root 密碼

範本只在第一次啟動時設定一次 `root-password`。之後改機密不會改到密碼。請登入後在 CoAI 裡更改。

### 備份與還原

- `coai-mysql`：`coai` 資料庫裡的帳號、對話和額度。
- 磁碟區 `coai-data`：`/config/config.yaml` 存放管理設定和通路金鑰，`/storage` 存放上傳檔案。
- Secret `coai-secrets`：換掉 `secret` 會讓登入權杖失效。
- Secret `coai-mysql-app`：`password` 要和資料庫帳號 `coai` 的密碼一致。

`coai-dragonfly` 只存快取，可以略過。

備份期間先停止 CoAI，讓檔案和資料庫的內容一致：

1. 到 `coai` 的**設定** → **備份**，按**備份這個磁碟**。這要先裝 K8up，設定一次就好。詳見[設定磁碟備份](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/volumes/#設定磁碟備份)。
2. 到服務的**設定** → **副本與資源**，把**副本數**設為 0，或執行 `kubectl -n <namespace> scale statefulset/coai --replicas=0`。等服務停止後再繼續。
3. 打開 `coai-mysql`，按**更多** → **匯出**。
4. 在磁碟旁按**立即備份**。檢查並套用變更。等磁碟顯示**成功**。
5. 全部備份完成後，把**副本數**調回 1。

`config.yaml` 裡有管道的 API 金鑰。請妥善保管備份。資料庫和磁碟的排程備份在不同時間執行，內容可能對不上。

還原後打開舊對話，下載當時上傳的檔案。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `coai` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。資料庫和快取都能連線之後，副本才會啟動。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件顯示 `OOMKilled` 代表服務記憶體不足，請到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直停在等待中，請看網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### root 無法登入

設定容器在每個磁碟區上只會設定一次密碼。如果你在 CoAI 裡改過密碼，請用改過的那個。忘記密碼時，在 `coai` 服務打開終端機，執行 `/chat root <新密碼>`，密碼長度為 6 到 36 個字元。

### 模型沒有回應

在**後台管理** → **管道設定**打開該管道，確認它已啟用並列出了這個模型。再到 `coai` 服務的**日誌**分頁找服務商回傳的錯誤。
