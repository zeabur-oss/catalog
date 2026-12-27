## 簡介

[Temporal](https://temporal.io/) 把背景工作寫成工作流程（workflow），也就是一段會呼叫其他服務、等待和重試的程式碼。Temporal 會記下每個步驟，伺服器或應用程式重新啟動後，工作流程會從停下的地方繼續。程式碼跑在你自己的應用程式裡，稱為 worker，SDK 支援 Go、Java、Python、TypeScript、.NET、PHP 和 Ruby。

這個範本會執行 Temporal 伺服器、網頁介面和 PostgreSQL 資料庫，安裝完就有 `default` 命名空間可以用。沒有工作流程時，伺服器大約使用 250 MiB 記憶體，網頁介面大約 20 MiB。

這個範本裡的 Temporal 沒有登入驗證，只有同一個專案的應用程式連得到，所以請裝在使用它的應用程式所在的專案。

## 開始使用

1. 在 Zeabur 開源版打開 `temporal-ui` 服務。**概覽**顯示副本已就緒時，伺服器和命名空間也都準備好了，大約需要一分鐘。
2. 網頁介面沒有公開網域，要在你的電腦用 kubectl 打開，過程中讓這個指令一直執行。kubectl 還沒連上叢集時，見[用 kubectl 登入](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/from-outside/#用-kubectl-登入)。

   ```sh
   kubectl -n <namespace> port-forward service/temporal-ui 8080:8080
   ```

   接著打開 `http://localhost:8080`。
3. 從你的電腦跑第一個工作流程。在第二個終端機轉送伺服器的連接埠：

   ```sh
   kubectl -n <namespace> port-forward service/temporal 7233:7233
   ```
4. 把這段程式存成 `hello.py`：

   ```python
   import asyncio, os
   from datetime import timedelta
   from temporalio import activity, workflow
   from temporalio.client import Client
   from temporalio.worker import Worker

   @activity.defn
   async def greet(name: str) -> str:
       return f"Hello, {name}!"

   @workflow.defn
   class Greeting:
       @workflow.run
       async def run(self, name: str) -> str:
           return await workflow.execute_activity(greet, name, start_to_close_timeout=timedelta(seconds=10))

   async def main():
       client = await Client.connect(os.environ["TEMPORAL_ADDRESS"], namespace=os.environ["TEMPORAL_NAMESPACE"])
       async with Worker(client, task_queue="hello", workflows=[Greeting], activities=[greet]):
           print(await client.execute_workflow(Greeting.run, "Zeabur", id="hello-1", task_queue="hello"))

   if __name__ == "__main__":
       asyncio.run(main())
   ```
5. 在第三個終端機執行。畫面會印出 `Hello, Zeabur!`，網頁介面也會列出狀態是 **Completed** 的工作流程 `hello-1`。

   ```sh
   pip install temporalio
   TEMPORAL_ADDRESS=localhost:7233 TEMPORAL_NAMESPACE=default python hello.py
   ```
6. 要讓同一個專案裡的應用程式連線，在它的**變數**分頁加上：

   ```dotenv
   TEMPORAL_ADDRESS=temporal:7233
   TEMPORAL_NAMESPACE=default
   ```

其他語言見 Temporal 的 [SDK 指南](https://docs.temporal.io/develop)。

## 設定

### 已結束的工作流程保留多久

`default` 命名空間會把已結束的工作流程保留 3 天。要修改時，先照步驟 3 轉送連接埠，再在你的電腦使用 [Temporal CLI](https://docs.temporal.io/cli)：

```sh
temporal operator namespace update -n default --retention 30d
```

### 新增命名空間

可以替每個環境或團隊各建一個命名空間。同樣先轉送連接埠，再執行：

```sh
temporal operator namespace create -n staging --retention 72h
```

### 修改伺服器限制

打開 `temporal` 服務的**檔案**，編輯 `dynamic.yaml`，伺服器每分鐘會重新讀取一次。詳見 Temporal 文件的 [Dynamic configuration](https://docs.temporal.io/references/dynamic-configuration)。`NUM_HISTORY_SHARDS` 在第一次啟動時就固定了，請不要修改。

### 升級

新版伺服器啟動前，初始化容器會先更新資料庫結構。Temporal 一次只能升一個次要版本，例如從 1.33 升到 1.34，所以範本的次要版本有變動時，請不要跳過中間的版本。詳見 Temporal 文件的 [Upgrade the Temporal server](https://docs.temporal.io/self-hosted-guide/upgrade-server)。

### 備份與還原

- `temporal-db`：用同一份 S3 備份保留 `temporal` 的工作流程和歷程，以及 `temporal_visibility` 的搜尋資料。只匯出一個資料庫會漏掉另一個。

先暫停用戶端和 worker，再停掉 `temporal-ui` 和 `temporal`。

還原後用工作流程 ID 核對事件歷程，再啟動 worker。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 網頁介面一直沒有就緒

網頁介面會等伺服器啟動。在 Zeabur 開源版打開 `temporal` 服務，確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本啟動不了時，打開**部署紀錄**，切到**事件**。不用 Zeabur 開源版時，用 `kubectl -n <namespace> logs deployment/temporal --all-containers` 看日誌。

### 應用程式連不上

確認應用程式在同一個專案，而且位址是 `temporal:7233`，前面不加 `http://`。網路政策會擋下其他專案的應用程式。

### 工作流程一直停在 Running

要有 worker 在監聽同一個 task queue，工作流程才會往下走。在網頁介面打開這個工作流程，檢查 task queue 有沒有 worker，並確認 worker 和啟動工作流程的程式用的名稱相同。
