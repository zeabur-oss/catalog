## 简介

[pgAdmin](https://www.pgadmin.org/) 是管理 PostgreSQL 的网页。你可以在浏览器里看数据表、修改数据、执行 SQL 和备份，数据库不用对外开放。

这个模板在你的域名后面运行一个 pgAdmin。管理员账号一开始就有，外人不能注册。安装时填的 PostgreSQL 已经列在列表里。

## 开始使用

1. 在 Zeabur 开源版打开 `pgadmin` 服务。**概览**显示副本已就绪，pgAdmin 就可以使用了。第一次启动大约要一分钟。域名在**网络**标签页的**公开域名**中。
2. 获取管理员的密码。打开**变量**标签页，点击 `PGADMIN_DEFAULT_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `pgadmin-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret pgadmin-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 打开域名，用安装时填的邮箱和这个密码登录。
4. 展开左侧的 **Servers**，点击你的数据库。pgAdmin 会让你输入数据库用户 `app` 的密码。用 PostgreSQL 模板创建的数据库，密码在 Zeabur 开源版里：打开数据库，在**概览**的**连接**区块，点击密码旁的**显示**。也可以用 kubectl 读取：

   ```sh
   kubectl -n <namespace> get secret postgresql-app -o jsonpath='{.data.password}' | base64 -d
   ```

   勾选 **Save Password**，以后就不用再输入。
5. 要执行 SQL，在左侧选中数据库 `app`，再打开 **Tools** → **Query Tool**。

## 配置

### 数据库或用户不叫 app

列表默认数据库是 `app`，用户也是 `app`。要修改，在 pgAdmin 的服务器上点击右键，打开 **Properties**，再到 **Connection** 标签页修改 **Maintenance database** 和 **Username**。

### 添加其他数据库

在 **Servers** 上点击右键，打开 **Register** → **Server**。名称可以自己取，再到 **Connection** 标签页填主机、端口、数据库和用户。同一个项目的数据库，主机填 Service 名称，例如 `postgresql-rw`。其他项目的数据库要加上项目的命名空间，例如 `postgresql-rw.<namespace>`。

### 更换密码

点击右上角的邮箱，再点击 **Change pgAdmin Password**。更换之后，机密变量 `pgadmin-secrets` 里自动生成的密码就不能用了。

### 开启两步验证

点击右上角的邮箱，再点击 **Two-Factor Authentication**，添加验证器应用。

### 添加其他人

点击右上角的邮箱，再点击 **User Management**，添加用户。每个人有自己的服务器列表和已保存的密码。

### 备份与恢复

- 卷 `pgadmin-data`（`/var/lib/pgadmin`）：用户和保存的服务器连接。所管理的 PostgreSQL 数据库需要另行备份。
- Secret `pgadmin-secrets`：`password` 仅供首次登录，恢复原账号后请使用当前密码。

先停止 `pgadmin` 再复制保存配置的 SQLite 数据库，避免数据不一致。

恢复后登录查看保存的服务器列表。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### pgAdmin 连不上数据库

信息说找不到这个名称，就是主机填错了，请跟数据库**连接**区块的**主机**对比。信息是 `password authentication failed`，就检查用户和密码。其他项目的数据库，也可能因为网络规则而拒绝连接。

### 忘记密码，或账号被锁住

密码输错十次，账号就会锁住。打开 `pgadmin` 服务的**终端**，换成你的邮箱和新密码后执行：

```sh
/venv/bin/python3 /pgadmin4/setup.py update-user you@example.com --password 'new-password'
/venv/bin/python3 -c "import sqlite3; c = sqlite3.connect('/var/lib/pgadmin/pgadmin4.db'); c.execute('UPDATE user SET locked = 0, login_attempts = 0'); c.commit()"
```

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `pgadmin` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
