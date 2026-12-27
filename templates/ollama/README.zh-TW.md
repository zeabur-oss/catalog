## 簡介

[Ollama](https://github.com/ollama/ollama) 執行大型語言模型，並透過 HTTP API 提供服務。

這個範本用 CPU 跑一個 Ollama，並準備了 50 GiB 的磁碟區放模型。它沒有網域、沒有網頁，也不用登入。不會預先載入任何模型。同一個專案的所有服務都能使用 API，所以請只部署在所有服務都可信任的專案裡。除非你在這個專案的設定裡允許，其他專案都連不進來。

## 開始使用

1. 在 Zeabur 開源版打開 `ollama` 服務。**概覽**顯示副本已就緒，服務就啟動好了。它沒有網域。
2. 同一個專案的服務用 `http://ollama:11434` 連線。如果專案沒有和其他專案隔離，用戶端的 Pod 還需要這個標籤：

   ```yaml
   templates.zeabur.com/ollama-client: "true"
   ```

3. 要從你的電腦使用 API，先轉發連接埠，再用 `http://localhost:11434`。Zeabur 開源版沒有轉發連接埠的介面，請用 kubectl：

   ```sh
   kubectl -n <namespace> port-forward service/ollama 11434
   ```

4. 下載模型。請先看過模型的授權和大小。Pod 的記憶體上限是 8 GiB，所以放不下大型模型。按 `ollama` 服務頁上方的**終端機**，執行：

   ```sh
   ollama pull <模型>
   ```

這個服務沒有密碼，所以範本不會建立機密。

## 設定

### 連接 OpenAI 用戶端

Ollama 有相容 OpenAI 的 API。把用戶端的 base URL 設成 `http://ollama:11434/v1`。用戶端需要一個 API 金鑰的值，但 Ollama 會忽略它，所以填任何文字都可以。詳見 Ollama 文件的 [OpenAI compatibility](https://docs.ollama.com/api/openai-compatibility)。

### 列出和移除模型

按 `ollama` 服務頁上方的**終端機**，執行：

```sh
ollama ls
ollama rm <模型>
```

詳見 Ollama 文件的 [CLI reference](https://docs.ollama.com/cli)。

## 疑難排解

### Pod 連線逾時

確認用戶端在同一個專案裡，位址是 `http://ollama:11434`。如果專案沒有和其他專案隔離，也要確認用戶端的 Pod 有「開始使用」裡的標籤。

### 模型很慢或載入不了

這個範本用 CPU 執行，記憶體上限是 8 GiB，一次只載入一個模型。按 `ollama` 服務頁上方的**終端機**，執行 `ollama ps` 看載入了什麼。模型放不下時，改選較小的模型。服務的**日誌**分頁會顯示原因。

```sh
ollama ps
```

詳見 Ollama 文件的 [FAQ](https://docs.ollama.com/faq) 和 [Troubleshooting](https://docs.ollama.com/troubleshooting)。
