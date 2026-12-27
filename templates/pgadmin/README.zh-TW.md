## 簡介

[pgAdmin](https://www.pgadmin.org/) 是管理 PostgreSQL 的網頁。你可以在瀏覽器裡看資料表、修改資料、執行 SQL 和備份，資料庫不用對外開放。

這個範本在你的網域後面執行一個 pgAdmin。管理員帳號一開始就有，外人不能註冊。安裝時填的 PostgreSQL 已經列在清單裡。

## 開始使用

1. 在 Zeabur 開源版打開 `pgadmin` 服務。**概覽**顯示副本已就緒，pgAdmin 就可以使用了。第一次啟動大約要一分鐘。網域在**網路**分頁的**公開網域**。
2. 取得管理員的密碼。打開**變數**分頁，按 `PGADMIN_DEFAULT_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `pgadmin-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret pgadmin-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 打開網域，用安裝時填的 Email 和這個密碼登入。
4. 展開左側的 **Servers**，按你的資料庫。pgAdmin 會要你輸入資料庫使用者 `app` 的密碼。用 PostgreSQL 範本建立的資料庫，密碼在 Zeabur 開源版裡：打開資料庫，在**概覽**的**連線**區塊，按密碼旁的**顯示**。也可以用 kubectl 讀取：

   ```sh
   kubectl -n <namespace> get secret postgresql-app -o jsonpath='{.data.password}' | base64 -d
   ```

   勾選 **Save Password**，以後就不用再輸入。
5. 要執行 SQL，在左側選資料庫 `app`，再打開 **Tools** → **Query Tool**。

## 設定

### 資料庫或使用者不叫 app

清單預設資料庫是 `app`，使用者也是 `app`。要修改，在 pgAdmin 的伺服器上按右鍵，打開 **Properties**，再到 **Connection** 分頁修改 **Maintenance database** 和 **Username**。

### 加入其他資料庫

在 **Servers** 上按右鍵，打開 **Register** → **Server**。名稱可以自己取，再到 **Connection** 分頁填主機、連接埠、資料庫和使用者。同一個專案的資料庫，主機填 Service 名稱，例如 `postgresql-rw`。其他專案的資料庫要加上專案的命名空間，例如 `postgresql-rw.<namespace>`。

### 更換密碼

按右上角的 Email，再按 **Change pgAdmin Password**。更換之後，機密變數 `pgadmin-secrets` 裡自動產生的密碼就不能用了。

### 開啟兩步驟驗證

按右上角的 Email，再按 **Two-Factor Authentication**，加入驗證器應用程式。

### 新增其他人

按右上角的 Email，再按 **User Management**，新增使用者。每個人有自己的伺服器清單和已儲存的密碼。

### 備份與還原

- 磁碟區 `pgadmin-data`（`/var/lib/pgadmin`）：帳號和儲存的伺服器連線。各 PostgreSQL 資料庫要另外備份。
- Secret `pgadmin-secrets`：`password` 是初始密碼。還原後要用目前的密碼登入。

先停掉 `pgadmin`，以免備份時仍在寫入存放設定的 SQLite 資料庫。

還原後登入，核對伺服器清單。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### pgAdmin 連不上資料庫

訊息說找不到這個名稱，就是主機填錯了，請跟資料庫**連線**區塊的**主機**比對。訊息是 `password authentication failed`，就檢查使用者和密碼。其他專案的資料庫，也可能因為網路規則而拒絕連線。

### 忘記密碼，或帳號被鎖住

密碼輸入錯誤十次，帳號就會鎖住。打開 `pgadmin` 服務的**終端機**，換成你的 Email 和新密碼後執行：

```sh
/venv/bin/python3 /pgadmin4/setup.py update-user you@example.com --password 'new-password'
/venv/bin/python3 -c "import sqlite3; c = sqlite3.connect('/var/lib/pgadmin/pgadmin4.db'); c.execute('UPDATE user SET locked = 0, login_attempts = 0'); c.commit()"
```

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `pgadmin` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。
