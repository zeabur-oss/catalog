## 簡介

這個範本跑一個由 CloudNativePG Operator 管理的 PostgreSQL 資料庫。建立時你可以選主版本、成員數、磁碟區大小和資源。

資料庫的映像檔來自 CloudNativePG 元件附的 PostgreSQL 映像檔目錄，不是這個範本。升級 CloudNativePG 元件時，目錄會換成每個主版本最新的小版本，每個用這份目錄的資料庫會一次一個成員，換成新的映像檔。只有一個成員的資料庫會短暫停止。換主版本不會自動進行：請匯出資料，再還原到新的資料庫。

資料庫名稱是 `app`，擁有者是使用者 `app`。

## 開始使用

1. 在 Zeabur 開源版的專案裡打開這個資料庫。**概覽**顯示它已就緒，就啟動好了。資料庫沒有網域，也沒有網頁。
2. 同一個專案裡的應用程式連到以資料庫名稱加上 `-rw` 命名的 Service，例如 `postgresql-rw`，連接埠 `5432`，資料庫用 `app`，使用者用 `app`。在**概覽**的**連線**區塊可以看到**主機**、**連接埠**、**資料庫**和**使用者名稱**，按密碼旁的**顯示**就能讀取密碼。要把這些值當成變數交給應用程式，按同一區塊的**接到服務**。
3. Operator 還會建立機密變數 `<名稱>-app`，例如 `postgresql-app`。專案裡沒有服務把它當成變數讀取，所以用 kubectl 讀取。密碼在 `password`：

   ```sh
   kubectl -n <namespace> get secret postgresql-app -o jsonpath='{.data.password}' | base64 -d
   ```

   `uri` 是現成的連線字串：

   ```sh
   kubectl -n <namespace> get secret postgresql-app -o jsonpath='{.data.uri}' | base64 -d
   ```

   這個資料庫沒有超級使用者登入。請從專案裡的應用程式或用戶端 Pod 使用連線字串。

## 設定

### 查看資料庫用哪個映像檔

在 Zeabur 開源版打開資料庫，**概覽**裡的版本就是它現在執行的版本。用 kubectl 的話，Cluster 的狀態會顯示 Pod 用的映像檔：

```sh
kubectl -n <namespace> get cluster <name> -o jsonpath='{.status.image}'
```

### 決定新的小版本何時進來

資料庫跟著映像檔目錄走，所以升級 CloudNativePG 元件時它會重新啟動。升級前先看計畫：裡面列出會重新啟動的資料庫，只有一個成員的會特別標示。想讓某個資料庫固定在一個映像檔，就在它的 Cluster 設定 `spec.imageName`，填上要用的映像檔和 digest。這個 Cluster 就不再跟著目錄。見 CloudNativePG 文件的 [Image catalog](https://cloudnative-pg.io/docs/devel/image_catalog/)。

### 備份資料

在 Zeabur 開源版打開資料庫，到**備份** → **設定備份**，就能定期備份到 S3 儲存桶。PostgreSQL 的備份需要 Barman Cloud 外掛。想馬上拿一份，按資料庫頁面右上角的**更多**，再按**匯出**。瀏覽器會下載一個用 `pg_dump --format=custom` 做出的 `.dump` 檔。見[設定 S3 備份](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups)和[下載資料庫轉儲檔](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump)。

### 換到另一個主版本

用想要的主版本建一個新的資料庫，再用 `pg_dump` 和 `pg_restore` 把資料複製過去。見 PostgreSQL 文件的 [Upgrading](https://www.postgresql.org/docs/current/upgrading.html)。
