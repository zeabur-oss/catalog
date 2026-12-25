## 簡介

[Caddy](https://caddyserver.com/) 是網頁伺服器，也能當反向代理。

這個範本在你的網域後面跑一個 Caddy。它對每個請求都只回一行純文字，不提供任何檔案。HTTPS 由叢集的 ingress 處理，所以 Caddy 的自動 HTTPS 和管理 API 都關閉。要改變它的行為，請編輯 ConfigMap 裡的 Caddyfile。

## 開始使用

1. 在 Zeabur 開源版打開 `caddy` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `caddy.example.com`。
2. 頁面會顯示 `Hello from Caddy deployed on Zeabur OSS!` 這行文字。不需要登入，範本也不會建立任何機密。
3. 要提供其他內容，請見「設定」。

## 設定

### 改變 Caddy 的行為

整份 Caddyfile 都在 ConfigMap `caddy` 的 `Caddyfile` 這個鍵裡。Caddy 只在啟動時讀取它。打開專案的**物件**頁面，打開 ConfigMap `caddy`，切換到 YAML 檢視，按**編輯**修改，檢查後套用。再按 `caddy` 服務頁上方的**重新啟動**。

根檔案系統是唯讀的。請保留含有 `admin off` 和 `auto_https off` 的全域選項區塊，以及網站位址 `:8080` 和後面的大括號。`health.caddyfile` 這個鍵在連接埠 2020 回應健康檢查，請不要更動，自己的網站也請用別的連接埠。詳見 Caddy 文件的 [The Caddyfile](https://caddyserver.com/docs/caddyfile)。

### 把請求轉給另一個服務

把 `respond` 那一行，換成指向同一個命名空間裡某個 Service 的 `reverse_proxy`：

```caddyfile
:8080 {
  reverse_proxy my-app:3000
}
```

詳見 Caddy 文件的 [reverse_proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy)。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `caddy` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本已就緒，而 Caddy 會轉送請求時，請檢查它轉送到的服務。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 編輯後新的 Pod 起不來

Caddyfile 有錯時，Caddy 不會啟動。新的 Pod 就緒之前，舊的 Pod 會繼續提供服務，所以網站不會中斷。打開 `caddy` 服務的**日誌**分頁，用上方的選擇器選新的副本，看 Caddy 記下的錯誤。在**物件**頁面修正 ConfigMap，再按一次**重新啟動**。`caddy validate` 的用法見 Caddy 文件的 [Command line](https://caddyserver.com/docs/command-line#caddy-validate)。
