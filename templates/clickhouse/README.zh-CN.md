## 简介

[ClickHouse](https://clickhouse.com/) 是分析用的 SQL 数据库。事件、日志或指标积累成很大的数据表时，查询依然很快，大部分语法也和 PostgreSQL、MySQL 差不多。

这个模板运行一台 ClickHouse 服务器，数据表存在卷上。同一个项目里的应用用密码连接，没有公开域名。

## 开始使用

1. 在 Zeabur 开源版打开 `clickhouse` 服务。**概览**显示副本已就绪，数据库就启动好了。
2. 运行第一个查询。点击服务页上方的**终端**，启动客户端，密码已经带好了：

   ```sh
   clickhouse-client
   ```

   接着创建一张数据表，添加两行数据，再读出来：

   ```sql
   CREATE TABLE visits (time DateTime, page String) ENGINE = MergeTree ORDER BY time;
   INSERT INTO visits VALUES (now(), '/home'), (now(), '/pricing');
   SELECT page, count() FROM visits GROUP BY page;
   ```

   输入 `exit` 可以退出客户端。
3. 连接同一个项目里的应用。打开应用的**变量**，点击**编辑**，把下面几行粘贴到名称栏。你的应用用的变量名可能不同：

   ```dotenv
   CLICKHOUSE_URL=http://clickhouse:8123
   CLICKHOUSE_USER=default
   CLICKHOUSE_DATABASE=default
   ```

   更改生效后，点击**读取配置文件或机密变量**，选择 `clickhouse-secrets`，再选**单个键**和 `password`，变量名填 `CLICKHOUSE_PASSWORD`。

   大部分库使用 `8123` 端口的 HTTP。客户端使用原生协议时，主机填 `clickhouse`，端口填 `9000`。
4. 想查看密码时，打开 `clickhouse` 服务的**变量**，点击 `CLICKHOUSE_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `clickhouse-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret clickhouse-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

## 配置

### 用浏览器查询

ClickHouse 有一个简单的查询页面。先把端口转发到你的电脑：

```sh
kubectl -n <namespace> port-forward service/clickhouse 8123
```

再打开 `http://localhost:8123/play`，在右上角输入用户 `default` 和密码，就能运行查询。详见 ClickHouse 文档的 [HTTP interface](https://clickhouse.com/docs/interfaces/http)。

### 为单个应用创建用户

用户 `default` 可以修改所有数据。应用只需要一个数据库时，在 `clickhouse-client` 运行下面的语句，密码换成你自己的：

```sql
CREATE DATABASE shop;
CREATE USER shop IDENTIFIED BY '<密码>';
GRANT ALL ON shop.* TO shop;
```

详见 ClickHouse 文档的 [Access control and account management](https://clickhouse.com/docs/operations/access-rights)。

### 增加内存

模板把内存上限设为 4 GiB，缓存和导入用的线程也设得比较小。ClickHouse 最多使用上限的 90%。要运行大型 join 或处理很多数据时，到**设置** → **计算资源**调高**内存上限**。详见 ClickHouse 文档的 [Usage recommendations](https://clickhouse.com/docs/operations/tips)。

### 备份与恢复

- 卷 `clickhouse-data`（`/var/lib/clickhouse`）：表数据和表结构。
- Secret `clickhouse-secrets`：缺少 `password`，客户端无法登录。

暂停数据采集，保持服务器运行。对每个库执行下方的 SQL，另外保存用户和授权信息。

ClickHouse 用一条语句就能把备份写到 S3 存储。在 `clickhouse-client` 运行：

```sql
BACKUP DATABASE default TO S3('https://<端点>/<存储桶>/clickhouse-1', '<访问密钥>', '<私有密钥>');
```

每次备份都要换一个文件夹名称。恢复时用 `RESTORE DATABASE default FROM S3(...)`。详见 ClickHouse 文档的 [Backup and restore](https://clickhouse.com/docs/operations/backup)。

恢复后核对表结构，再看常用查询的结果是否一致。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

### 服务器自己的记录

`system.query_log` 的查询记录保留 7 天。ClickHouse 存放自身指标和追踪数据的数据表都已关闭，闲置的服务器不会占满卷。详见 ClickHouse 文档的 [System tables](https://clickhouse.com/docs/operations/system-tables)。

## 故障排除

### 查询出现 MEMORY_LIMIT_EXCEEDED

这个查询需要的内存超过服务器能用的量。先用数据表 `ORDER BY` 的列筛选，或少读几列，也可以照上面的方法调高**内存上限**。服务器会继续运行。

### 客户端出现 AUTHENTICATION_FAILED

用户是 `default`，密码是 `clickhouse-secrets` 的 `password`。客户端没有发送密码时，也会出现这个错误。

### 服务一直没有就绪

在 Zeabur 开源版打开 `clickhouse` 服务，先看**日志**标签页，再打开**部署记录**，切换到**事件**。事件出现 `OOMKilled` 时，到**设置** → **计算资源**调高**内存上限**。详见 Zeabur 开源版文档的[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
