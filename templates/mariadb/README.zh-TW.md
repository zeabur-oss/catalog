## 簡介

這個範本跑一個由 MariaDB Operator 管理的 MariaDB 資料庫。建立時你可以選版本、磁碟區大小和資源。磁碟區用叢集預設的 StorageClass。

範本跑 MariaDB 12.3，這是長期支援的版本系列，用一個以 digest 固定的映像檔，新的資料庫會拿到目錄列出的最新小版本。目錄換成更新的小版本時，現有的資料庫會保留原本的映像檔，要等你更新它才會換。MariaDB 11.8 也能用：把版本輸入項設成 11.8 的映像檔，它要符合輸入項的格式，也就是 `docker.io/mariadb:<版本>@sha256:<digest>`。

資料庫名稱是 `app`，擁有者是使用者 `app`。Operator 會產生 `app` 和 `root` 的密碼。

## 開始使用

1. 在 Zeabur 開源版的專案裡打開這個資料庫。**概覽**顯示它已就緒，就啟動好了。資料庫沒有網域，也沒有網頁。
2. 同一個專案裡的應用程式連到以資料庫命名的 Service，例如 `mariadb`，連接埠 `3306`，資料庫用 `app`，使用者用 `app`。在**概覽**的**連線**區塊可以看到**主機**、**連接埠**、**資料庫**和**使用者名稱**，按密碼旁的**顯示**就能讀取密碼。要把這些值當成變數交給應用程式，按同一區塊的**接到服務**。
3. Operator 把 `app` 的密碼放在機密變數 `<名稱>-app`，例如 `mariadb-app`，鍵是 `password`。專案裡沒有服務把它當成變數讀取，所以用 kubectl 讀取：

   ```sh
   kubectl -n <namespace> get secret mariadb-app -o jsonpath='{.data.password}' | base64 -d
   ```

   `root` 的密碼在機密變數 `<名稱>-root`，鍵是 `password`。`root` 只用來管理伺服器，不要給應用程式用。

## 設定

### 查看資料庫用哪個映像檔

在 Zeabur 開源版打開資料庫，**概覽**裡的版本就是它現在執行的版本。用 kubectl 的話：

```sh
kubectl -n <namespace> get mariadb <name> -o jsonpath='{.spec.image}'
```

### 更新到新的小版本

在 Zeabur 開源版打開資料庫的設定。目錄列出它這個版本更新的小版本時，設定裡會出現**更新到**那個版本。資料庫會用新的映像檔重新啟動，所以只有一個成員的資料庫會短暫停止。不用 Zeabur 開源版的話，把 MariaDB 的 `spec.image` 設成新的映像檔，連同 digest。Operator 維持預設的更新策略 `ReplicasFirstPrimaryLast`：一次重新啟動一個副本，最後才是主要。見 Operator 文件的 [Updates](https://github.com/mariadb-operator/mariadb-operator/blob/main/docs/updates.md)。

### 跑不只一個成員

範本只建立一個成員。要加副本，在同一次編輯裡，把 MariaDB 的 `spec.replicas` 設成數量，`spec.replication.enabled` 設成 `true`。只改其中一個，Operator 會拒絕。在 Zeabur 開源版，到資料庫的設定改成員數。見 Operator 文件的 [Replication](https://github.com/mariadb-operator/mariadb-operator/blob/main/docs/replication.md)。

### 備份與還原

- `mariadb`：資料庫 `app` 和另外建立的資料庫。
- Secret `mariadb-app`：應用程式用 `password` 連線。`mariadb-root` 裡的 `password` 只供管理用。

還原後用新伺服器的 `app` 帳密登入，核對一筆舊資料。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

### 從 11.8 換到 12.3

先備份資料。接著把 MariaDB 的 `spec.updateStrategy.mariadbAutoUpgradeEnabled` 設成 `true`，之後再把 `spec.image` 設成 12.3 的映像檔。伺服器重新啟動時會執行 `mariadb-upgrade`。不支援從 12.3 換回 11.8：請把備份還原到一個新的 11.8 資料庫。見 Operator 文件的 [Server updates](https://github.com/mariadb-operator/mariadb-operator/blob/main/docs/updates.md#server-updates) 和 MariaDB 文件的 [Upgrading MariaDB](https://mariadb.com/docs/server/server-management/install-and-upgrade-mariadb/upgrading)。
