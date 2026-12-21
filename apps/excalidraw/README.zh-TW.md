## 簡介

[Excalidraw](https://excalidraw.com/) 是在瀏覽器裡畫手繪風格圖表的白板。畫好後可以存成檔案，或匯出成圖片。

這個範本在你的網域後面跑一個 Excalidraw。它只提供靜態檔案，不儲存任何東西，也沒有登入，所以任何打開網域的人都能畫圖。圖都留在訪客自己的瀏覽器裡。

## 開始使用

1. 在 Zeabur 開源版打開 `excalidraw` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，就是你在安裝表單填的網域，例如 `excalidraw.example.com`。
2. 打開網域就能開始畫。用選單把圖存成 `.excalidraw` 檔案，或匯出成圖片。

## 設定

### 圖存在哪裡

Excalidraw 把目前的圖存在瀏覽器的本機儲存空間。訪客清除網站資料後就會不見，重要的圖請存成檔案。

### Excalidraw 自己代管的服務

發佈的映像檔是用 excalidraw.com 的設定建置的。即時協作、分享連結和圖形庫瀏覽，會讓訪客的瀏覽器連到 Excalidraw 代管的伺服器，例如 `oss-collab.excalidraw.com` 和 `json.excalidraw.com`。範本無法更改這些位址。繪圖、存成檔案和匯出都不會用到它們。

### 映像檔版本

Excalidraw 在 Docker Hub 只發佈 `latest` 這個標籤。範本用摘要固定映像檔，有新摘要時，Renovate 會開 pull request 提議更新。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `excalidraw` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

### 畫的圖不見了

圖存在畫它的那個瀏覽器裡。請用同一個瀏覽器和使用者設定檔打開網域。存成檔案的圖，可以從選單再開啟。
