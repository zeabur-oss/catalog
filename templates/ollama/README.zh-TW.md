## 簡介

[Ollama](https://github.com/ollama/ollama) 執行大型語言模型，並透過 HTTP API 提供服務。

這個範本用 CPU 跑 Ollama，模型放在 50 GiB 的磁碟區，剛裝好時裡面沒有模型。服務沒有公開網域，也不用登入。只要連得上 API 就能管理模型，請先確認專案的網路規則允許哪些服務連線。

## 開始使用

1. 在 Zeabur 開源版打開 `ollama` 服務。**概覽**顯示副本已就緒，服務就啟動好了。它沒有網域。
2. 在同一個專案用 `http://ollama:11434` 連線。範本的 NetworkPolicy 允許同一個命名空間裡帶有以下標籤的 Pod 連入。如果專案另有允許服務互連的規則，沒有標籤也可能連得上。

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

### 備份與還原

- 磁碟區 `ollama-data`（`/data`）：下載及自訂的模型。確定能再下載相同版本的才可以略過。

比對還原後的 `ollama ls` 和備份前的模型清單。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### Pod 連線逾時

請確認用戶端和 Ollama 在同一個命名空間，位址是 `http://ollama:11434`，而且 Pod 已加上「開始使用」的標籤。

### 模型很慢或載入不了

這個範本用 CPU 執行，記憶體上限是 8 GiB，一次只載入一個模型。按 `ollama` 服務頁上方的**終端機**，執行 `ollama ps` 看載入了什麼。模型放不下時，改選較小的模型。服務的**日誌**分頁會顯示原因。

```sh
ollama ps
```

詳見 Ollama 文件的 [FAQ](https://docs.ollama.com/faq) 和 [Troubleshooting](https://docs.ollama.com/troubleshooting)。
