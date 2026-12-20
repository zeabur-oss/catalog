## 簡介

[RSSHub](https://github.com/DIYgod/RSSHub) 能把網站、社群動態與 API 轉換成 RSS、Atom 或 JSON 訂閱源，讓任何 RSS 閱讀器（例如 `miniflux` 範本）訂閱。

這個範本執行單一無狀態的 RSSHub 實例，使用記憶體快取並預設開啟存取金鑰保護，映像檔採用不含內建 Chromium 的官方精簡版。

## 開始使用

1. 在 Zeabur 開源版打開 `rsshub` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，也就是你在安裝表單填的網域。
2. 從機密變數 `rsshub-secrets` 的 `access-key` 讀取自動產生的存取金鑰。打開**環境變數**，在**來自設定檔和機密變數**點 `rsshub-secrets`，再按 `access-key` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `rsshub-secrets` 的 `access-key`：

   ```sh
   kubectl -n <namespace> get secret rsshub-secrets -o jsonpath='{.data.access-key}' | base64 -d
   ```

3. 到 [RSSHub 路由目錄](https://docs.rsshub.app/zh/routes/popular)挑一條路由，加進閱讀器時在網址後面附上 `?key=<access-key>`：

   ```text
   https://<你的網域>/github/issue/zeabur-oss/catalog?key=<access-key>
   ```

## 設定

### 不暴露主金鑰分享單一訂閱源

除了 `?key=<access-key>`，RSSHub 也支援 `?code=<code>`，其中 `<code>` 是 `<路由路徑><access-key>`（例如 `/github/issue/zeabur-oss/catalog<access-key>`）的 MD5 雜湊值。每組 `code` 只對該條路由有效。詳見[訪問控制配置](https://docs.rsshub.app/zh/deploy/config#access-control-configurations)。

### 加上游網站的權杖或 Cookie

部分路由需要 API 權杖或網站 Cookie（例如 `GITHUB_ACCESS_TOKEN`）才能讀取內容或提高速率上限。請到 `rsshub` 服務的**環境變數**分頁新增對應變數。詳見[路由專屬配置](https://docs.rsshub.app/zh/deploy/config#route-specific-configurations)。

### 開啟無頭瀏覽器路由

精簡版 `diygod/rsshub` 映像檔不含 Chromium。如果某條路由需要瀏覽器渲染，可在同一個命名空間部署 `browserless` 範本，並在 `rsshub` 服務設定 `PUPPETEER_WS_ENDPOINT`（例如 `ws://browserless:3000?token=<browserless-token>`）。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `rsshub` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本一直重新啟動時，打開**部署紀錄**，切到**事件**。如果事件寫著 `OOMKilled`，到**設定** → **運算資源**調高**記憶體上限**。詳見[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

網域或憑證一直停在等待中時，看[加上公開網域與 HTTPS](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)的「遇到問題」。

### 訂閱源路由回傳 403 Authentication failed

這個範本預設開啟 `ACCESS_KEY`。首頁 `/` 不用憑證就能打開，但所有訂閱源路由（以及 `/healthz`）都必須帶上 `?key=<access-key>` 或 `?code=<code>`。請依**開始使用**的步驟從機密變數 `rsshub-secrets` 讀取 `access-key`。
