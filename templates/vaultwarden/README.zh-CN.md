## 简介

[Vaultwarden](https://github.com/dani-garcia/vaultwarden) 是密码管理器，可以搭配 Bitwarden 的应用和浏览器扩展使用。

这个模板在你的域名后面运行一个 Vaultwarden 服务器。注册功能是关闭的，由管理员在管理页面逐一邀请用户。管理页面需要令牌，令牌在部署时自动生成。

## 开始使用

1. 在 Zeabur 开源版打开 `vaultwarden` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**，也就是你在安装表单填的域名。
2. 获取管理员令牌。打开**变量**，点击 `ADMIN_TOKEN` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `vaultwarden-secrets` 的 `admin-token`：

   ```sh
   kubectl -n <namespace> get secret vaultwarden-secrets -o jsonpath='{.data.admin-token}' | base64 -d
   ```

3. 打开 `https://<你的域名>/admin`，输入令牌。
4. 在管理页面填写要邀请的邮箱。模板没有配置 SMTP 服务，系统不会发邀请邮件，请把注册链接发给对方。
5. 受邀的人打开 `https://<你的域名>`，用受邀的邮箱注册。之后在 Bitwarden 的应用里，把你的域名当成服务器地址登录。

## 配置

### 更换管理员令牌

在服务的**变量**标签页点击**编辑**，再点击 `ADMIN_TOKEN` 下方的**到机密变量修改**。填入新的 `admin-token`，点击**加入变更**，再点击**保存**。在弹出的窗口点击**一并重启**，然后应用变更。这个令牌就是管理页面的密码。如果你在管理页面保存过设置，令牌也会一起存下来，并取代机密变量里的值。这时请改在管理页面修改 **Admin token/Argon2 PHC**。详见 [Enabling admin page](https://github.com/dani-garcia/vaultwarden/wiki/Enabling-admin-page)。

### 关闭管理页面

在服务的**变量**标签页移除 `ADMIN_TOKEN`，然后应用变更。如果你没有在管理页面保存过设置，页面这时就关闭了。

如果保存过，令牌也会留在 `/data/config.json`，页面仍然开着。请点击服务页上方的**终端**，用这个命令清空令牌，再点击**重启**：

```sh
sed -i 's/"admin_token": *"[^"]*"/"admin_token": ""/' /data/config.json
```

### 备份与恢复

- 卷 `vaultwarden-data`（`/data`）：密码库、附件、密钥和已有的 `config.json`。请加密保存。
- Secret `vaultwarden-secrets`：访问管理页需要 `admin-token`，`config.json` 中的设置优先。管理令牌不能解锁密码库。

先停止 `vaultwarden` 再备份卷，避免 SQLite 数据不一致。

恢复后用测试账号的主密码打开一条已有记录。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `vaultwarden` 服务，确认**概览**显示副本已就绪，再看**日志**标签页。副本一直重启时，打开**部署记录**，切换到**事件**。如果事件显示 `OOMKilled`，到**设置** → **计算资源**调高**内存上限**。详见[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

域名或证书一直处于等待中时，看[添加公开域名与 HTTPS](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)的“遇到问题”。

### 管理页面又要求输入令牌

管理员会话默认只有 20 分钟，请重新输入令牌。详见 [Enabling admin page](https://github.com/dani-garcia/vaultwarden/wiki/Enabling-admin-page)。

### 受邀的人没有收到邮件

这个模板没有配置 SMTP 服务器，所以 Vaultwarden 不会发邮件。请自己通知每位用户，他们可以用受邀的邮箱注册。
