## 簡介

這個範本跑一個由 MOCO Operator 管理的 MySQL 8.4 資料庫。建立時你可以選成員數、磁碟區大小和資源。有三個或五個成員時，其中一個是主要，其他的是副本，主要故障時接手。

範本用 digest 固定 MySQL 映像檔，目錄會把它換成 MySQL 8.4 最新的小版本。已經在跑的資料庫會留在原本的映像檔，直到你改了它 `MySQLCluster` 的映像檔。MOCO 接著一次重新啟動一個成員，等叢集恢復正常，才重新啟動下一個。只有一個成員的資料庫會短暫停止。MySQL 不能換回舊的映像檔。

名為 `<名稱>-app-setup` 的 Job，例如 `mysql-app-setup`，會建立資料庫 `app` 和使用者 `app`，這個使用者只有這個資料庫的權限。

## 開始使用

1. 在 Zeabur 開源版的專案裡打開這個資料庫。**概覽**顯示它已就緒，就啟動好了。資料庫沒有網域，也沒有網頁。
2. 同一個專案裡的應用程式連到以資料庫名稱命名、前面加上 `moco-`、後面加上 `-primary` 的 Service，例如 `moco-mysql-primary`，連接埠 `3306`，資料庫用 `app`，使用者用 `app`。在**概覽**的**連線**區塊可以看到**主機**、**連接埠**、**資料庫**和**使用者名稱**，按密碼旁的**顯示**就能讀取密碼。要把這些值當成變數交給應用程式，按同一區塊的**接到服務**。
3. 使用者 `app` 的密碼在機密 `<名稱>-app`（例如 `mysql-app`）的 `password`。沒有 Zeabur 開源版的話，用 kubectl 讀取：

   ```sh
   kubectl -n <namespace> get secret <name>-app -o jsonpath='{.data.password}' | base64 -d
   ```

   MOCO 把自己的管理員密碼放在機密 `moco-<名稱>`，例如 `moco-mysql`。不要把它們交給應用程式。

## 設定

### 查看資料庫用哪個映像檔

用 kubectl 的話，`MySQLCluster` 會顯示 `mysqld` 容器的映像檔：

```sh
kubectl -n <namespace> get mysqlcluster <name> -o jsonpath='{.spec.podTemplate.spec.containers[0].image}'
```

### 換到較新的小版本

先做備份。再把 `mysqld` 容器的映像檔設成這個範本最新版本裡的映像檔，連同 digest：

```sh
kubectl -n <namespace> patch mysqlcluster <name> --type=json \
  -p '[{"op":"replace","path":"/spec/podTemplate/spec/containers/0/image","value":"<image>"}]'
```

MOCO 會先重新啟動副本，最後才是主要，而且重新啟動主要之前，會先把主要移到別的成員。見 MOCO 文件的 [Upgrading mysqld](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/upgrading.md) 和 [RollingUpdate strategy](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/rolling-update-strategy.md)。

### 備份與還原

- `mysql`：`app` 和其他應用程式資料庫。刪除 `MySQLCluster` 時 MOCO 會一併刪除磁碟區。
- Secret `mysql-app`：`password` 要符合新伺服器的 `app` 帳號密碼才能連線。

還原後用 `app` 登入，比對一筆舊資料。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 安裝後應用程式連不上

MOCO 先啟動 MySQL，接著 Job `<名稱>-app-setup` 才建立使用者 `app`，這要花幾分鐘。用 `kubectl -n <namespace> get mysqlcluster <name>` 查看資料庫，用 `kubectl -n <namespace> get job <name>-app-setup` 查看 Job。見 MOCO 文件的 [Cluster status](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/usage.md#cluster-status)。
