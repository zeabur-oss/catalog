## 简介

[phpMyAdmin](https://www.phpmyadmin.net/) 是 MariaDB 和 MySQL 的网页界面。你可以在浏览器里浏览数据表、执行 SQL，以及导入或导出数据。

这个模板在你的域名后面运行 phpMyAdmin，并把它接到一个数据库服务器，默认是同一个项目里 MariaDB 模板创建的 `mariadb` 服务。phpMyAdmin 没有自己的账号，你用数据库的用户登录。

## 开始使用

1. 先创建数据库，例如用 MariaDB 模板。在 phpMyAdmin 的安装表单里，**数据库主机**保留 `mariadb`，或填你的数据库的服务名称。
2. 在 Zeabur 开源版打开 `phpmyadmin` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `phpmyadmin.example.com`。
3. 用数据库的用户和密码登录。MariaDB 模板的用户是 `app`，密码在机密变量 `mariadb-app` 的 `password`。在 Zeabur 开源版打开数据库，在**连接**点击密码旁的**显示**。不用 Zeabur 开源版时，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret mariadb-app -o jsonpath='{.data.password}' | base64 -d
   ```

   用户 `app` 只能修改数据库 `app`。要管理整个服务器，改用 `root` 登录，密码在机密变量 `mariadb-root`。

4. 机密变量 `phpmyadmin-secrets` 里的 `blowfish-secret` 是 phpMyAdmin 加密登录 cookie 的密钥。平时用不到。改了它，所有人都要重新登录。

## 配置

### 连接到另一个数据库

phpMyAdmin 只会连接安装表单里的服务器。要换一个，修改 `phpmyadmin` 服务的 `PMA_HOST` 和 `PMA_PORT` 再重新启动。在 Zeabur 开源版，到**变量**修改。

### 保护登录页面

任何人打开你的域名都能尝试登录。请使用强密码，并用只有必要权限的用户登录。不用 phpMyAdmin 时，把服务的副本数调成零。

### 导入大文件

phpMyAdmin 接受最大 64 MB 的上传。要允许更大的文件，把 `phpmyadmin` 服务的 `UPLOAD_LIMIT` 改成例如 `256M` 再重新启动。大型导入也需要更多内存，到**设置** → **计算资源**调高**内存上限**。

### 备份数据

phpMyAdmin 不保存数据，数据在数据库里。按数据库模板的说明备份，或在 phpMyAdmin 用**导出**。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `phpmyadmin` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 登录失败

`Cannot log in to the MySQL server` 表示用户或密码错误。`mysqli::real_connect(): (HY000/2002)` 表示 phpMyAdmin 连不到服务器。确认数据库已就绪，且 `PMA_HOST` 和 `PMA_PORT` 与它的服务名称和端口一致。
