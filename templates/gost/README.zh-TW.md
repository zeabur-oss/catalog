## 簡介

[GOST](https://gost.run/en/) 是代理伺服器。應用程式和工具把流量交給它轉送，網站看到的就是你伺服器的位址。

這個範本執行一個 GOST，提供兩個共用密碼的代理：連接埠 `8080` 是 HTTP 代理，也能轉送 HTTPS；連接埠 `1080` 是 SOCKS5 代理。你開放連接埠之前，只有叢集內連得到。

## 開始使用

1. 在 Zeabur 開源版打開 `gost` 服務。**概覽**顯示副本已就緒，代理就可以使用了。
2. 取得密碼。打開**變數**，按 `PROXY_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `gost-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret gost-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

   使用者名稱固定是 `proxy`。

3. 讓同一個專案裡的應用程式經過代理連線。許多應用程式會讀取下面這些環境變數，請加到應用程式的**變數**，並把 `<password>` 換成你的密碼：

   ```sh
   HTTP_PROXY=http://proxy:<password>@gost:8080
   HTTPS_PROXY=http://proxy:<password>@gost:8080
   NO_PROXY=localhost,127.0.0.1,.svc,.cluster.local
   ```

   `HTTPS_PROXY` 的開頭也是 `http://`，應用程式到 HTTPS 網站之間的內容仍然是加密的。應用程式用到的其他服務名稱，例如 `postgresql-rw`，也要加進 `NO_PROXY`。curl 等工具只認小寫的 `http_proxy`。

4. 應用程式要你填 SOCKS5 代理時，主機填 `gost`，連接埠填 `1080`，使用者填 `proxy`，再填密碼。只有一個欄位時，填這個位址：

   ```text
   socks5h://proxy:<password>@gost:1080
   ```

   用 `socks5h` 時，由代理查詢網站的 DNS；用 `socks5` 時，由應用程式自己查詢。

## 設定

### 從自己的電腦使用代理

打開 `gost` 服務的**網路**，在**連線位址**按**開放連接埠**，HTTP 選 `8080`，SOCKS5 選 `1080`，檢查後套用。新的位址出現後，依你開放的連接埠選一個指令測試：

```sh
curl -x http://proxy:<password>@<位址>:8080 https://ifconfig.me
curl -x socks5h://proxy:<password>@<位址>:1080 https://ifconfig.me
```

回應的內容就是網站看到的位址。用戶端傳送密碼時沒有加密，所以請在防火牆限制誰能連進來，不再需要時就關閉連接埠。詳見 Zeabur 開源版文件的[開放連接埠到網際網路](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/networking/#開放連接埠到網際網路)。

### 更改密碼

打開 `gost` 服務的**變數**，按**編輯**，再按 `PROXY_PASSWORD` 下方的**到機密變數修改**。填入新的 `password`，按**加入變更**，再按**儲存**。在跳出的視窗按**一併重新啟動**，然後套用變更。密碼會放在網址裡，所以只能用英文字母、數字、`-` 和 `_`。使用代理的應用程式也要一起更新密碼。

### 擋掉某個位址範圍

代理連得到專案裡的其他服務。要擋掉某個範圍，打開 `gost` 服務的**設定**，切換到 **YAML**，在兩個 `-L` 參數後面加上 `?bypass=` 和位址範圍，例如 `-L=http://proxy:$(PROXY_PASSWORD)@:8080?bypass=10.0.0.0/8,192.168.0.0/16`，檢查後套用。這裡檢查的是用戶端要求的位址，指向私有位址的網域名稱還是能通過。詳見 [Bypass](https://gost.run/en/concepts/bypass/)。

## 疑難排解

### 代理回應 407，或用戶端顯示驗證錯誤

使用者名稱或密碼錯誤，或是沒有填寫。使用者名稱是 `proxy`，密碼請重新複製一次，前後不要有空白。

### 應用程式沒有經過代理

有些應用程式不會讀取 `HTTP_PROXY` 和 `HTTPS_PROXY`，請在應用程式裡找代理設定。每次連線都會在 `gost` 的**日誌**分頁留下紀錄，可以用來確認應用程式有沒有經過代理。

### 應用程式連不到專案裡的其他服務

應用程式可能把這些流量也送到代理了。把服務名稱加進應用程式的 `NO_PROXY`，再重新啟動應用程式。
