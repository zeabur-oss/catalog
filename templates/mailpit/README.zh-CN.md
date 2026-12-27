## 简介

[Mailpit](https://mailpit.axllent.org/) 是测试用的收件箱。应用把邮件发给 Mailpit，不发给真正的邮件服务器，你在网页上看邮件。开发和测试环境用它，测试邮件就不会发到真人手里。

这个模板运行一个 Mailpit。网页在你的域名后面，要用密码登录。SMTP 服务器只给同一个项目的服务使用。Mailpit 不会把邮件转发出去。

## 开始使用

1. 在 Zeabur 开源版打开 `mailpit` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，例如 `mailpit.example.com`。
2. 获取密码。打开**变量**标签页，点击 `UI_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `mailpit-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret mailpit-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 打开域名，浏览器会要求输入用户名和密码。用户名填 `admin`，密码填上一步拿到的值。
4. 把同一个项目的应用接到 Mailpit。不用用户名、密码和 TLS。每个应用的变量名称不同，例如：

   ```sh
   SMTP_HOST=mailpit
   SMTP_PORT=1025
   SMTP_SECURE=false
   ```

5. 让应用发一封邮件到任意地址，例如 `test@example.com`，邮件会马上出现在网页上。

## 配置

### 在自动化测试里读取邮件

测试程序可以用 API 读取邮件，用户名和密码与网页相同：

```sh
curl -u 'admin:<密码>' https://mailpit.example.com/api/v1/messages
```

详见 [API 文档](https://mailpit.axllent.org/docs/api-v1/)。

### 保留更多邮件

Mailpit 保留最新的 500 封邮件。要保留更多，到 `mailpit` 服务的**变量**修改 `MP_MAX_MESSAGES`，再重启。邮件存在 2 GiB 的卷上，重启后还在。详见 [Runtime options](https://mailpit.axllent.org/docs/configuration/runtime-options/)。

### 备份与恢复

- 卷 `mailpit-data`（`/data`）：SQLite 邮箱 `mailpit.db` 和配套文件。
- Secret `mailpit-secrets`：网页和 API 都需要 `password` 才能访问。

暂停 SMTP 客户端，停止 Mailpit 后再复制，避免 SQLite 数据不一致。

恢复后检查一封旧邮件的主题和正文。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 应用发不出邮件

应用要跟 Mailpit 在同一个项目。确认主机是 `mailpit`、端口是 `1025`，并且关闭 TLS 和 STARTTLS，也没有填用户名。

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `mailpit` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
