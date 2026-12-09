## 簡介

這個範本跑一個由 Percona Operator for MongoDB 管理的 MongoDB 副本集。建立時你可以選版本、成員數、磁碟區大小和資源，也可以選 Operator 要不要自己更新資料庫。磁碟區用叢集預設的 StorageClass。

預設是 MongoDB 8.0，一個以 digest 固定的 Percona Server for MongoDB 映像檔，也就是 Percona 針對目錄安裝的 Operator 版本所建議的小版本。MongoDB 7.0 也能用：把版本輸入項設成同一個 Percona 版本的 7.0 映像檔（含 digest），並把自動更新輸入項設成 `7.0-recommended` 或 `disabled`。成員數輸入項可填 `1`、`3` 或 `5`。

資料庫名稱是 `app`，使用者 `app` 只能讀寫這個資料庫。Operator 會產生 `app` 和它自己系統使用者的密碼。

### 安裝之前

- Percona Server for MongoDB 採用 SSPL-1.0 授權，這份授權並未通過 OSI 認可。把資料庫提供給別人之前，先讀[授權](https://www.mongodb.com/legal/licensing/server-side-public-license)的第 13 節。
- 每個成員的 init 容器執行 Operator 的映像檔。這個映像檔以 UBI 10 為基礎，amd64 節點需要支援 x86-64-v3 的 CPU。
- 每個成員需要自己的節點：Operator 不會把同一個副本集的兩個成員放在同一個節點。叢集有三個或五個節點時，才選三個或五個成員。

## 開始使用

1. 在 Zeabur 開源版的專案裡打開這個資料庫。**概覽**顯示它已就緒，就啟動好了。資料庫沒有網域，也沒有網頁。
2. 同一個專案裡的應用程式連到以資料庫命名、後面加上 `-rs0` 的 Service，例如 `mongodb-rs0`，連接埠 `27017`，資料庫用 `app`，使用者用 `app`。在**概覽**的**連線**區塊可以看到**主機**、**連接埠**、**資料庫**和**使用者名稱**，按密碼旁的**顯示**就能讀取密碼。要把這些值當成變數交給應用程式，按同一區塊的**接到服務**。連線字串長這樣：

   ```text
   mongodb://app:<password>@mongodb-rs0:27017/app?replicaSet=rs0&authSource=app
   ```

3. Operator 把 `app` 的密碼放在機密變數 `<名稱>-custom-user-secret`，例如 `mongodb-custom-user-secret`，鍵是 `app`。沒有 Zeabur 開源版的話，用 kubectl 讀取：

   ```sh
   kubectl -n <namespace> get secret mongodb-custom-user-secret -o jsonpath='{.data.app}' | base64 -d
   ```

   Operator 把它自己系統使用者（例如 `databaseAdmin`）的密碼放在機密變數 `<名稱>-secrets`。不要給應用程式用。

## 設定

### 自動更新

輸入項目**自動更新**決定 `PerconaServerMongoDB` 的 `spec.upgradeOptions.apply`：

- `8.0-recommended` 和 `7.0-recommended` 會開啟更新。請用跟你設的版本一樣的那個。第一次啟動時，以及之後每天 UTC 02:00，Operator 會向 Percona 的版本服務（`check.percona.com`）查詢這個主版本建議的小版本，並把 `spec.image` 設成它。它設定的映像檔只有標籤、沒有 digest。查詢會送出資料庫的 ID、Kubernetes 版本、平台、叢集大小和開啟了哪些功能。如果這裡選的主版本跟 **MongoDB 版本**不同，資料庫會以這個輸入項目的主版本啟動。
- `disabled` 會關閉更新。Operator 不會送任何東西給 Percona，資料庫會保留原本的映像檔，直到你更新它。目錄的元件已經關掉 Operator 的遙測。

之後要開啟或關閉更新，改 `spec.upgradeOptions.apply`。在 Zeabur 開源版，用資料庫的設定。詳見 Operator 文件的 [Upgrade the database](https://docs.percona.com/percona-operator-for-mongodb/update-db.html)。

映像檔改變時，Operator 的 `SmartUpdate` 會一次重新啟動一個次要成員，接著讓主要成員退位，再重新啟動它。只有一個成員的資料庫會短暫停止。

### 查看資料庫用哪個映像檔

在 Zeabur 開源版打開資料庫，**概覽**裡的版本就是它現在執行的版本。用 kubectl 的話：

```sh
kubectl -n <namespace> get perconaservermongodb <name> -o jsonpath='{.spec.image}'
```

### 更新到新的小版本

自動更新關閉時，在 Zeabur 開源版打開資料庫的設定。目錄列出它這個版本更新的小版本時，設定會提供**更新到**那個版本。沒有 Zeabur 開源版的話，把 `PerconaServerMongoDB` 的 `spec.image` 設成帶 digest 的映像檔。只用 Percona 版本服務針對這個 Operator 版本列出的版本，見 `https://check.percona.com/versions/v1/psmdb-operator/1.23.1`。

### 備份資料

在 Zeabur 開源版打開資料庫，到**備份** → **設定備份**，就能依排程備份到 S3 儲存桶。範本裡的 `spec.backup` 預設關閉，Percona Backup for MongoDB 的映像檔已經固定。詳見[設定 S3 備份](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups)和 Operator 文件的 [Backups](https://docs.percona.com/percona-operator-for-mongodb/backups.html)。

### 從 7.0 換到 8.0

先備份資料。接著在同一次編輯裡，把 `spec.image` 設成 8.0 的映像檔；如果開著自動更新，也把 `spec.upgradeOptions.apply` 設成 `8.0-recommended`。範本把 `spec.upgradeOptions.setFCV` 設成 `false`，所以功能相容版本會維持 7.0，直到你自己調高。詳見 Operator 文件的 [Upgrade the database](https://docs.percona.com/percona-operator-for-mongodb/update-db.html) 和 MongoDB 文件的 [Upgrade a replica set to 8.0](https://www.mongodb.com/docs/manual/release-notes/8.0-upgrade-replica-set/)。
