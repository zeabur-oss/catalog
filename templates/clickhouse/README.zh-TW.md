## 簡介

[ClickHouse](https://clickhouse.com/) 是分析用的 SQL 資料庫。事件、日誌或指標累積成很大的資料表時，查詢仍然很快，大部分語法也和 PostgreSQL、MySQL 差不多。

這個範本執行一台 ClickHouse 伺服器，資料表存在磁碟區。同一個專案裡的應用程式用密碼連線，沒有公開網域。

## 開始使用

1. 在 Zeabur 開源版打開 `clickhouse` 服務。**概覽**顯示副本已就緒，資料庫就啟動好了。
2. 執行第一個查詢。按服務頁上方的**終端機**，啟動用戶端，密碼已經帶好了：

   ```sh
   clickhouse-client
   ```

   接著建立一張資料表，加入兩筆資料，再讀出來：

   ```sql
   CREATE TABLE visits (time DateTime, page String) ENGINE = MergeTree ORDER BY time;
   INSERT INTO visits VALUES (now(), '/home'), (now(), '/pricing');
   SELECT page, count() FROM visits GROUP BY page;
   ```

   輸入 `exit` 可以離開用戶端。
3. 連接同一個專案裡的應用程式。打開應用程式的**變數**，按**編輯**，把下面幾行貼到名稱欄。你的應用程式用的變數名稱可能不同：

   ```dotenv
   CLICKHOUSE_URL=http://clickhouse:8123
   CLICKHOUSE_USER=default
   CLICKHOUSE_DATABASE=default
   ```

   套用後，按**讀取設定檔或機密變數**，選 `clickhouse-secrets`，再選**單個鍵**和 `password`，變數名稱填 `CLICKHOUSE_PASSWORD`。

   大部分函式庫用 `8123` 連接埠的 HTTP。用戶端使用原生協定時，主機填 `clickhouse`，連接埠填 `9000`。
4. 想查看密碼時，打開 `clickhouse` 服務的**變數**，按 `CLICKHOUSE_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `clickhouse-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret clickhouse-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

## 設定

### 用瀏覽器查詢

ClickHouse 有一個簡單的查詢頁面。先把連接埠轉發到你的電腦：

```sh
kubectl -n <namespace> port-forward service/clickhouse 8123
```

再打開 `http://localhost:8123/play`，在右上角輸入使用者 `default` 和密碼，就能執行查詢。詳見 ClickHouse 文件的 [HTTP interface](https://clickhouse.com/docs/interfaces/http)。

### 為單一應用程式建立使用者

使用者 `default` 可以修改所有資料。應用程式只需要一個資料庫時，在 `clickhouse-client` 執行下面的指令，密碼換成你自己的：

```sql
CREATE DATABASE shop;
CREATE USER shop IDENTIFIED BY '<密碼>';
GRANT ALL ON shop.* TO shop;
```

詳見 ClickHouse 文件的 [Access control and account management](https://clickhouse.com/docs/operations/access-rights)。

### 增加記憶體

範本把記憶體上限設為 4 GiB，快取和匯入用的執行緒也設得比較小。ClickHouse 最多使用上限的 90%。要執行大型 join 或處理很多資料時，到**設定** → **運算資源**調高**記憶體上限**。詳見 ClickHouse 文件的 [Usage recommendations](https://clickhouse.com/docs/operations/tips)。

### 備份與還原

- 磁碟區 `clickhouse-data`（`/var/lib/clickhouse`）：資料表和結構。
- Secret `clickhouse-secrets`：用戶端要用 `password` 連線。

先暫停寫入，保留 ClickHouse 運作才能執行下方的 SQL。每個資料庫都要備份，帳號和權限另存。

ClickHouse 用一行指令就能把備份寫到 S3 儲存空間。在 `clickhouse-client` 執行：

```sql
BACKUP DATABASE default TO S3('https://<端點>/<儲存貯體>/clickhouse-1', '<存取金鑰>', '<私密金鑰>');
```

每次備份都要換一個資料夾名稱。還原時用 `RESTORE DATABASE default FROM S3(...)`。詳見 ClickHouse 文件的 [Backup and restore](https://clickhouse.com/docs/operations/backup)。

還原後比對資料表結構和常用查詢的結果。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

### 伺服器自己的紀錄

`system.query_log` 的查詢紀錄保留 7 天。ClickHouse 存放自身指標和追蹤資料的資料表都已關閉，閒置的伺服器不會占滿磁碟區。詳見 ClickHouse 文件的 [System tables](https://clickhouse.com/docs/operations/system-tables)。

## 疑難排解

### 查詢出現 MEMORY_LIMIT_EXCEEDED

這個查詢需要的記憶體超過伺服器能用的量。先用資料表 `ORDER BY` 的欄位篩選，或少讀幾個欄位，也可以照上面的方法調高**記憶體上限**。伺服器會繼續執行。

### 用戶端出現 AUTHENTICATION_FAILED

使用者是 `default`，密碼是 `clickhouse-secrets` 的 `password`。用戶端沒有送出密碼時，也會出現這個錯誤。

### 服務一直沒有就緒

在 Zeabur 開源版打開 `clickhouse` 服務，先看**日誌**分頁，再打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled` 時，到**設定** → **運算資源**調高**記憶體上限**。詳見 Zeabur 開源版文件的[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。
