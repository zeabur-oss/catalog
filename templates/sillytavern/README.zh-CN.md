## 简介

[SillyTavern](https://github.com/SillyTavern/SillyTavern) 是大语言模型的聊天前端。它连接你选的模型 API，并保存你的角色和对话。

这个模板在你的域名后面运行一个 SillyTavern。访问受一个 Basic 认证密码保护，密码在部署时自动生成。对话和设置存在卷里。

## 开始使用

如果你填写了其他**机密变量名称**，下文中的 `app-secrets` 都要换成你填的名称，命令里也一样。

1. 在 Zeabur 开源版打开 `sillytavern` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**，也就是你在安装表单填的域名。
2. 浏览器会要求登录。用户名是 `user`。密码在机密变量 `app-secrets` 的 `basic-password`。打开**变量**，点击 `SILLYTAVERN_BASICAUTHUSER_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `app-secrets` 的 `basic-password`：

   ```sh
   kubectl -n <namespace> get secret app-secrets -o jsonpath='{.data.basic-password}' | base64 -d
   ```

3. 没有另外的用户账号。登录后，配置你的模型 API 连接（见“配置”）。

## 配置

### 连接模型 API

点顶部栏的 API Connections，选择 API 类型和来源，输入你的 API 密钥，再点 Connect。详见 [Quick Start](https://docs.sillytavern.app/usage/quick-start/) 和 [API Connections](https://docs.sillytavern.app/usage/api-connections/)。

### 更改密码

在服务的**变量**标签页点击**编辑**，再点击 `SILLYTAVERN_BASICAUTHUSER_PASSWORD` 下方的**到机密变量修改**。填入新的 `basic-password`，点击**加入变更**，再点击**保存**。在弹出的窗口点击**一并重启**，然后应用变更。下次打开页面时，浏览器会要求输入新密码。

### 备份与恢复

- 卷 `sillytavern-data`（`/home/node/app/data`）：角色、聊天记录和配置。同一卷上的以下目录也要保存。
- `/home/node/app/plugins`：插件。
- `/home/node/app/public/scripts/extensions/third-party`：第三方扩展。
- `/home/node/app/backups`：本地备份。
- `secretName` 指定的 Secret（默认为 `app-secrets`）：网页登录需要 `basic-password`。

恢复后选择一个已有角色，查看聊天记录和配置。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `sillytavern` 服务，确认**概览**显示副本已就绪，再看**日志**选项卡。副本一直重启时，打开**部署记录**，切换到**事件**。如果事件显示 `OOMKilled`，到**设置** → **计算资源**调高**内存上限**。详见[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

域名或证书一直处于等待中时，看[添加公开域名与 HTTPS](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)的“遇到问题”。

### 浏览器一直要求登录

用户名用 `user`，密码用 `app-secrets` 的 `basic-password` 字段。更改密码之后，浏览器保存的旧密码就不能用了。
