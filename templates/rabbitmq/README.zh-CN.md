## 简介

[RabbitMQ](https://www.rabbitmq.com/) 是消息队列。一个应用把消息放进队列，另一个应用有空时再取出来处理。常用来执行发邮件这类后台任务，或在服务之间传递事件。

这个模板运行一个 RabbitMQ 节点，消息存在卷上。同一个项目的应用连接端口 `5672`，管理页面在你的域名后面。

## 开始使用

1. 在 Zeabur 开源版打开 `rabbitmq` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，例如 `rabbitmq.example.com`。
2. 获取密码。打开**变量**标签页，点击 `RABBITMQ_DEFAULT_PASS` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `rabbitmq-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret rabbitmq-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 打开域名，用 `admin` 和这个密码登录。页面会显示队列、连接和消息。
4. 连接同一个项目的应用。连接地址包含用户名、密码、主机 `rabbitmq` 和端口 `5672`：

   ```sh
   AMQP_URL=amqp://admin:<密码>@rabbitmq:5672
   ```

   用 Kubernetes manifest 部署时，密码直接从机密变量读取：

   ```yaml
   env:
     - name: RABBITMQ_PASSWORD
       valueFrom:
         secretKeyRef: {name: rabbitmq-secrets, key: password}
     - name: AMQP_URL
       value: amqp://admin:$(RABBITMQ_PASSWORD)@rabbitmq:5672
   ```

## 配置

### 给每个应用新增用户

登录管理页面，打开 **Admin**，点击 **Add a user**。创建后点击用户名，设置它在虚拟主机 `/` 的权限。详见 [Access control](https://www.rabbitmq.com/docs/access-control)。

### 更换 admin 的密码

在管理页面的 **Admin** 更换。RabbitMQ 只在第一次启动时读取机密变量，修改 `rabbitmq-secrets` 不会更换密码。换好之后，也要更新应用的设置。

### 重启后保留消息

队列要声明为 durable，消息要以 persistent 发出，RabbitMQ 才会写进卷。详见 [Queues](https://www.rabbitmq.com/docs/queues#durability)。

### 备份与恢复

- 卷 `rabbitmq-data`（`/var/lib/rabbitmq/mnesia`）：代理状态和持久化队列中的持久化消息。
- Secret `rabbitmq-secrets`：`password` 只在首次启动时生效，改过密码后要保存新密码才能登录。

1. 暂停消息发布。
2. 等消费者确认正在处理的消息后再停止消费。
3. 停止 `rabbitmq` 后再备份卷。恢复时节点名仍用 `rabbit@localhost`。

恢复后先检查队列的就绪消息数，再让客户端连接。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

### 更新到新版本

更新到新的次版本前，先在 RabbitMQ 管理页面的 **Admin** → **Feature Flags** 启用所有稳定的功能标志；新版本必需的标志没有启用时，RabbitMQ 会无法启动。详见 [Feature Flags](https://www.rabbitmq.com/docs/feature-flags)。

## 故障排除

### 应用能连接，但发不出消息

RabbitMQ 的内存用得太多，或卷剩余不到 500 MB 时，会暂停接收新消息，它的 **Overview** 页面也会显示告警。先让应用处理完队列里的消息，或到**设置** → **计算资源**调高**内存上限**。详见 [Memory and disk alarms](https://www.rabbitmq.com/docs/alarms)。

### 应用收到 ACCESS_REFUSED

用户名或密码错误。如果在管理页面换过密码，要用新的密码。

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `rabbitmq` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
