## 簡介

[RabbitMQ](https://www.rabbitmq.com/) 是訊息佇列。一個應用程式把訊息放進佇列，另一個應用程式有空時再取出來處理。常用來執行寄信這類背景工作，或在服務之間傳遞事件。

這個範本跑一個 RabbitMQ 節點，訊息存在磁碟區。同一個專案的應用程式連到連接埠 `5672`，管理頁面在你的網域後面。

## 開始使用

1. 在 Zeabur 開源版打開 `rabbitmq` 服務。**概覽**顯示副本已就緒，服務就啟動好了。網域在**網路**分頁的**公開網域**，例如 `rabbitmq.example.com`。
2. 取得密碼。打開**變數**分頁，按 `RABBITMQ_DEFAULT_PASS` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `rabbitmq-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret rabbitmq-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 打開網域，用 `admin` 和這組密碼登入。頁面會顯示佇列、連線和訊息。
4. 連接同一個專案的應用程式。連線網址包含使用者名稱、密碼、主機 `rabbitmq` 和連接埠 `5672`：

   ```sh
   AMQP_URL=amqp://admin:<密碼>@rabbitmq:5672
   ```

   用 Kubernetes manifest 部署時，密碼直接從機密變數讀取：

   ```yaml
   env:
     - name: RABBITMQ_PASSWORD
       valueFrom:
         secretKeyRef: {name: rabbitmq-secrets, key: password}
     - name: AMQP_URL
       value: amqp://admin:$(RABBITMQ_PASSWORD)@rabbitmq:5672
   ```

## 設定

### 替每個應用程式新增使用者

登入管理頁面，打開 **Admin**，按 **Add a user**。建立後點使用者名稱，設定它在虛擬主機 `/` 的權限。詳見 [Access control](https://www.rabbitmq.com/docs/access-control)。

### 更換 admin 的密碼

在管理頁面的 **Admin** 更換。RabbitMQ 只在第一次啟動時讀取機密變數，修改 `rabbitmq-secrets` 不會更換密碼。換好之後，也要更新應用程式的設定。

### 重新啟動後保留訊息

佇列要宣告為 durable，訊息要以 persistent 送出，RabbitMQ 才會寫進磁碟區。詳見 [Queues](https://www.rabbitmq.com/docs/queues#durability)。

### 備份與還原

- 磁碟區 `rabbitmq-data`（`/var/lib/rabbitmq/mnesia`）：伺服器狀態和持久佇列中的持久訊息。
- Secret `rabbitmq-secrets`：`password` 只在首次啟動時設定。改過密碼要另外記下，還原後才登得進去。

1. 先暫停發送訊息。
2. 等接收端確認已處理手上的訊息，再停掉接收端。
3. 停掉 `rabbitmq` 後備份磁碟區。還原時沿用節點名稱 `rabbit@localhost`。

還原後先核對佇列裡可取用的訊息數，再接回用戶端。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

### 更新到新版本

更新到新的次版本前，先在 RabbitMQ 管理頁面的 **Admin** → **Feature Flags** 啟用所有穩定的功能旗標；新版本必要的旗標沒有啟用時，RabbitMQ 會無法啟動。詳見 [Feature Flags](https://www.rabbitmq.com/docs/feature-flags)。

## 疑難排解

### 應用程式連得上，但送不出訊息

RabbitMQ 的記憶體用太多，或磁碟區剩不到 500 MB 時，會暫停接收新訊息，它的 **Overview** 頁面也會顯示警示。先讓應用程式處理完佇列裡的訊息，或到**設定** → **運算資源**調高**記憶體上限**。詳見 [Memory and disk alarms](https://www.rabbitmq.com/docs/alarms)。

### 應用程式收到 ACCESS_REFUSED

使用者名稱或密碼錯誤。如果在管理頁面換過密碼，要用新的密碼。

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `rabbitmq` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。
