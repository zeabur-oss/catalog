## 簡介

[Crawl4AI](https://github.com/unclecode/crawl4ai) 用真正的瀏覽器打開網頁，再轉成 AI 模型容易讀懂的 Markdown。應用程式透過 HTTP 呼叫。它也能截圖、產生 PDF、在背景抓取大量網頁，AI 代理則可以透過 MCP 使用。

這個範本在你的網域後面執行一個 Crawl4AI 伺服器。每次呼叫都要帶權杖，權杖在部署時自動產生。

This product includes software developed by UncleCode (https://x.com/unclecode) as part of the Crawl4AI project (https://github.com/unclecode/crawl4ai).

## 開始使用

1. 在 Zeabur 開源版打開 `crawl4ai` 服務。**概覽**顯示副本已就緒，就可以使用了。第一次啟動要下載超過 2 GB 的映像檔，可能需要幾分鐘。網域在**網路**分頁的**公開網域**。
2. 取得權杖。打開**變數**分頁，按 `CRAWL4AI_API_TOKEN` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `crawl4ai-secrets` 的 `api-token`：

   ```sh
   kubectl -n <namespace> get secret crawl4ai-secrets -o jsonpath='{.data.api-token}' | base64 -d
   ```

3. 把一個網頁轉成 Markdown。換成你的網域和權杖：

   ```sh
   curl https://crawl4ai.example.com/md \
     -H "Authorization: Bearer <token>" \
     -H "Content-Type: application/json" \
     -d '{"url": "https://example.com"}'
   ```

   回應的 `markdown` 就是網頁內容。

想在瀏覽器試用，就打開網域的 `/playground`，在上方填入權杖，再按 **Set**。

同一個專案裡的應用程式不需要網域，加上這些變數就能連線：

```sh
CRAWL4AI_URL=http://crawl4ai:11235
CRAWL4AI_API_TOKEN=<token>
```

## 設定

### 讓 AI 代理透過 MCP 連線

在代理裡加入這個位址，並帶上標頭 `Authorization: Bearer <token>`。以 Claude Code 為例：

```sh
claude mcp add --transport sse crawl4ai https://crawl4ai.example.com/mcp/sse \
  --header "Authorization: Bearer <token>"
```

### 讓 AI 模型回答網頁的問題

`/llm` 和 `/md` 的 `llm` 篩選方式要用到 AI 服務。打開**變數**分頁，加入服務與模型的名稱，還有金鑰：

```sh
LLM_PROVIDER=openai/gpt-6-luna
LLM_API_KEY=your-key
```

詳見 Crawl4AI 文件的 [LLM 設定](https://docs.crawl4ai.com/core/self-hosting/)。

### 同時打開更多網頁

伺服器最多同時打開 10 個網頁，其餘的會等待。十個大型網頁大約用 2.5 GB 記憶體，上限是 4 GB。想打開更多，先到**設定** → **運算資源**調高**記憶體上限**，再修改 `crawl4ai-config` 檔案裡 `pool` 的 `max_pages`，然後重新啟動服務。

## 疑難排解

### 呼叫時收到 401

標頭必須是 `Authorization: Bearer <token>`，值就是 `CRAWL4AI_API_TOKEN`。

### 呼叫時收到「URL blocked」

Crawl4AI 只會打開公開網址，私有網路和叢集裡的服務都會被拒絕。

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `crawl4ai` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。
