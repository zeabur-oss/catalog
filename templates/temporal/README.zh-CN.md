## 简介

[Temporal](https://temporal.io/) 把后台任务写成工作流（workflow），也就是一段会调用其他服务、等待和重试的代码。Temporal 会记下每个步骤，服务器或应用重启后，工作流会从停下的地方继续。代码跑在你自己的应用里，称为 worker，SDK 支持 Go、Java、Python、TypeScript、.NET、PHP 和 Ruby。

这个模板会运行 Temporal 服务器、网页界面和 PostgreSQL 数据库，安装完就有 `default` 命名空间可以用。没有工作流时，服务器大约使用 250 MiB 内存，网页界面大约 20 MiB。

这个模板里的 Temporal 没有登录验证，只有同一个项目的应用能连接，所以请装在使用它的应用所在的项目。

## 开始使用

1. 在 Zeabur 开源版打开 `temporal-ui` 服务。**概览**显示副本已就绪时，服务器和命名空间也都准备好了，大约需要一分钟。
2. 网页界面没有公开域名，要在你的电脑上用 kubectl 打开，过程中让这个命令一直运行。kubectl 还没连上集群时，见[用 kubectl 登录](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/from-outside/#用-kubectl-登录)。

   ```sh
   kubectl -n <namespace> port-forward service/temporal-ui 8080:8080
   ```

   然后打开 `http://localhost:8080`。
3. 从你的电脑跑第一个工作流。在第二个终端转发服务器的端口：

   ```sh
   kubectl -n <namespace> port-forward service/temporal 7233:7233
   ```
4. 把这段程序保存为 `hello.py`：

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
5. 在第三个终端运行。屏幕会打印 `Hello, Zeabur!`，网页界面也会列出状态是 **Completed** 的工作流 `hello-1`。

   ```sh
   pip install temporalio
   TEMPORAL_ADDRESS=localhost:7233 TEMPORAL_NAMESPACE=default python hello.py
   ```
6. 要让同一个项目里的应用连接，在它的**变量**标签页加上：

   ```dotenv
   TEMPORAL_ADDRESS=temporal:7233
   TEMPORAL_NAMESPACE=default
   ```

其他语言见 Temporal 的 [SDK 指南](https://docs.temporal.io/develop)。

## 配置

### 已结束的工作流保留多久

`default` 命名空间会把已结束的工作流保留 3 天。要修改时，先按步骤 3 转发端口，再在你的电脑上使用 [Temporal CLI](https://docs.temporal.io/cli)：

```sh
temporal operator namespace update -n default --retention 30d
```

### 添加命名空间

可以给每个环境或团队各建一个命名空间。同样先转发端口，再运行：

```sh
temporal operator namespace create -n staging --retention 72h
```

### 修改服务器限制

打开 `temporal` 服务的**文件**，编辑 `dynamic.yaml`，服务器每分钟会重新读取一次。详见 Temporal 文档的 [Dynamic configuration](https://docs.temporal.io/references/dynamic-configuration)。`NUM_HISTORY_SHARDS` 在第一次启动时就固定了，请不要修改。

### 升级

新版服务器启动前，初始化容器会先更新数据库结构。Temporal 一次只能升一个次要版本，例如从 1.33 升到 1.34，所以模板的次要版本有变动时，请不要跳过中间的版本。详见 Temporal 文档的 [Upgrade the Temporal server](https://docs.temporal.io/self-hosted-guide/upgrade-server)。

### 备份与恢复

- `temporal-db`：`temporal` 保存工作流和历史记录，`temporal_visibility` 保存搜索数据。请用同一份 S3 备份保留两个库。

先暂停客户端和工作进程，再停止 `temporal-ui` 和 `temporal`。

恢复后根据工作流 ID 核对事件历史，再启动工作进程。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 网页界面一直没有就绪

网页界面会等服务器启动。在 Zeabur 开源版打开 `temporal` 服务，确认**概览**显示副本已就绪，再看**日志**标签页。副本启动不了时，打开**部署记录**，切换到**事件**。不用 Zeabur 开源版时，用 `kubectl -n <namespace> logs deployment/temporal --all-containers` 查看日志。

### 应用连不上

确认应用在同一个项目，而且地址是 `temporal:7233`，前面不加 `http://`。网络策略会拦下其他项目的应用。

### 工作流一直停在 Running

要有 worker 在监听同一个 task queue，工作流才会往下走。在网页界面打开这个工作流，检查 task queue 有没有 worker，并确认 worker 和启动工作流的程序用的名称相同。
