## 簡介

這個範本跑一個由 Dragonfly Operator 管理的 Dragonfly 資料庫。Dragonfly 是存在記憶體裡的資料庫，使用 Redis 協定，所以 Redis 的用戶端和函式庫都能用。建立時你可以選成員數、快照磁碟區大小和資源。

Dragonfly 的映像檔來自 Dragonfly Operator 元件，不是這個範本。把元件升級到有新 Dragonfly 映像檔的版本時，每個用這個範本建立的資料庫都會換成新的映像檔並重新啟動：先是副本，最後是主要。只有一個成員的資料庫會短暫停止。

Dragonfly 採用 BUSL-1.1 授權，不是開放原始碼。你不能把它當成託管服務或記憶體資料庫產品提供給別人。見[授權條款](https://github.com/dragonflydb/dragonfly/blob/main/LICENSE.md)。

## 開始使用

1. 在 Zeabur 開源版的專案裡打開這個資料庫。**概覽**顯示它已就緒，就啟動好了。資料庫沒有網域，也沒有網頁。
2. 同一個專案裡的應用程式連到以資料庫名稱命名的 Service，例如 `dragonfly`，連接埠 `6379`，用密碼登入，不用使用者名稱。在**概覽**的**連線**區塊可以看到**主機**和**連接埠**，按密碼旁的**顯示**就能讀取密碼。要把這些值當成變數交給應用程式，按同一區塊的**接到服務**。
3. 密碼存在機密變數 `<名稱>-auth`（例如 `dragonfly-auth`）的 `password`。用 kubectl 讀取：

   ```sh
   kubectl -n <namespace> get secret <name>-auth -o jsonpath='{.data.password}' | base64 -d
   ```

   用戶端用 `redis://:<password>@dragonfly:6379` 這樣的網址連線。

## 設定

### 查看資料庫用哪個映像檔

用 kubectl 的話，資料庫的 StatefulSet 會顯示 Pod 用的映像檔：

```sh
kubectl -n <namespace> get statefulset <name> -o jsonpath='{.spec.template.spec.containers[0].image}'
```

### 決定新的映像檔何時進來

資料庫跟著 Dragonfly Operator 元件走，所以元件升級到新的 Dragonfly 映像檔時，它會重新啟動。升級前先看計畫。想讓某個資料庫固定在一個映像檔，就在它的 Dragonfly 設定 `spec.image`，填上要用的映像檔和 digest。這個資料庫就不再跟著元件。見 Dragonfly 文件的 [Dragonfly configuration](https://www.dragonflydb.io/docs/managing-dragonfly/operator/dragonfly-configuration)。

### 快照

每個成員每小時和停止時，都會把快照存到自己的磁碟區，啟動時再載入最新的一份。快照不算備份：它和成員在同一個磁碟區上。Zeabur 開源版沒有提供 Dragonfly 的備份。見 Dragonfly 文件的 [Saving backups](https://www.dragonflydb.io/docs/managing-dragonfly/backups)。

### 記憶體和執行緒

Dragonfly 每個 CPU 跑一個執行緒，每個執行緒至少要 256 MB 的資料上限。每個成員給 2 個 CPU 時，資料上限至少設成 `512mb`，每個成員的記憶體要比資料上限大，例如 `768Mi`。見 Dragonfly 文件的 [Flags](https://www.dragonflydb.io/docs/managing-dragonfly/flags)。

### 備份與還原

- `dragonfly`：各成員的快照存在各自的磁碟區，掛載路徑以該成員的設定為準。
- Secret `dragonfly-auth`：用戶端需要 `password` 才能連線。

只用來快取就能重建。若要保留資料，先暫停寫入，等下一份快照完成後複製到叢集外。Dragonfly 沒有**備份**分頁。

啟動前先把快照放到成員的空白磁碟區。

還原後核對一個已知鍵的值和到期時間。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)
