## 簡介

[code-server](https://github.com/coder/code-server) 在遠端伺服器執行 Visual Studio Code，讓你直接透過瀏覽器寫程式、從 Open VSX 安裝擴充套件，以及使用內建終端機。

這個範本在 HTTPS 與密碼保護後面跑一個 `code-server` 實例，並把 `/home/coder`（包含 `/home/coder/workspace` 工作區目錄、編輯器設定與已安裝的擴充套件）保存在 `10Gi` 的 PersistentVolumeClaim。

## 開始使用

1. 在 Zeabur 開源版打開 `code-server` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，也就是你在安裝表單填的網域。
2. 從機密變數 `code-server-secrets` 的 `password` 讀取自動產生的登入密碼。打開**變數**，按 `PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `code-server-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret code-server-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 在瀏覽器打開 `https://<你的網域>/`，貼上密碼登入，即可在 `/home/coder/workspace` 開始工作。

## 設定

### 在沒有 sudo 與 apt 的環境安裝開發工具

這個範本依 Restricted Pod Security Standard 執行，且根檔案系統唯讀，因此已停用 `sudo` 與 `apt`。映像檔已內建 `git`、`git-lfs`、`curl`、`wget`、`ssh`、`zsh`、`vim` 與 `nano`。若要安裝程式語言執行環境或 CLI 工具（例如 `uv`、`rustup`、`fnm` 或 `mise`），請安裝在 `/home/coder` 下（例如 `~/.local/bin`），不用 root 權限也能在重新啟動後保留。

### 預覽開發中的網頁服務

在內建終端機啟動開發伺服器（例如監聽 `3000` 連接埠）後，可在瀏覽器打開 `https://<你的網域>/proxy/3000/`，透過已驗證的 `code-server` 工作階段直接連線。詳見 [Accessing web services](https://coder.com/docs/code-server/guide#accessing-web-services)。

### 更換登入密碼

修改機密變數 `code-server-secrets` 裡的 `password` 後，請重新啟動 `code-server` 服務，讓 Pod 重新載入新的環境變數。

### 備份與還原

- 磁碟區 `code-server-data`（`/home/coder`）：工作區、編輯器設定和擴充功能。
- Secret `code-server-secrets`：登入編輯器要用 `password`。

停機前先存好正在編輯的檔案。

還原後開啟原專案，核對檔案和擴充功能。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `code-server` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本一直重新啟動時，打開**部署紀錄**，切到**事件**。如果事件寫著 `OOMKilled`（啟動大型語言伺服器時較常見），到**設定** → **運算資源**調高**記憶體上限**。詳見[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。

網域或憑證一直停在等待中時，看[加上公開網域與 HTTPS](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)的「遇到問題」。

### 執行 sudo 或 apt-get 出現 Operation not permitted 或 Read-only file system

容器已關閉提權（`allowPrivilegeEscalation: false`），且根目錄 `/` 為唯讀掛載。請把使用者層級的套件與語言版本管理工具安裝在 `/home/coder` 目錄下，不要修改系統目錄。
