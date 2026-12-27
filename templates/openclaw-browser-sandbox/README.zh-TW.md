## 簡介

這個範本跑一個無頭 Chrome，讓 [OpenClaw](https://docs.openclaw.ai/tools/browser/remote) 或其他服務透過 Chrome DevTools 協定（CDP）操作。

這個瀏覽器只給單一可信任的擁有者使用。它沒有網頁，不用登入，也沒有權杖。同一個專案的所有服務都能控制瀏覽器，所以請只部署在所有服務都可信任的專案裡。除非你在這個專案的設定裡允許，其他專案都連不進來。

## 開始使用

1. 在 Zeabur 開源版打開 `openclaw-sandbox-browser` 服務。**概覽**顯示副本已就緒，服務就啟動好了。它沒有網域。
2. 如果專案沒有和其他專案隔離，用戶端的 Pod 需要這個標籤。OpenClaw 範本的 Pod 已經有了：

   ```yaml
   templates.zeabur.com/openclaw-browser-sandbox-client: "true"
   ```
3. 在該 Pod 裡，把下面的位址當成 CDP 端點：

   ```text
   http://openclaw-sandbox-browser:9222
   ```

   連得進來的人都能完全控制瀏覽器。

## 設定

### 連接 OpenClaw

把 `browser.profiles.<name>.cdpUrl` 設成上面的位址，並讓該設定檔成為預設：

```json5
{
  browser: {
    enabled: true,
    defaultProfile: "sandbox",
    profiles: {
      sandbox: { cdpUrl: "http://openclaw-sandbox-browser:9222" },
    },
  },
}
```

位址用 `http://` 開頭時，OpenClaw 會透過 `/json/version` 找到 WebSocket 端點。詳見 [Remote and hosted browsers](https://docs.openclaw.ai/tools/browser/remote)。

## 疑難排解

### 瀏覽器一直重新啟動或沒有回應

在 Zeabur 開源版打開 `openclaw-sandbox-browser` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。打開**部署紀錄**，切到**事件**。如果事件寫著 `OOMKilled`，到**設定** → **運算資源**調高**記憶體上限**。詳見[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 用戶端連不上

確認用戶端在同一個專案裡，位址是 `http://openclaw-sandbox-browser:9222`。如果專案沒有和其他專案隔離，也要確認用戶端的 Pod 有「開始使用」裡的標籤。詳見 [Remote and hosted browsers](https://docs.openclaw.ai/tools/browser/remote)。
