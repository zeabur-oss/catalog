## 简介

[CoAI](https://github.com/coaidev/coai)（原名 ChatNio）是把多家模型服务商放在同一个界面后面的聊天网站。管理员把服务商添加为渠道，设置价格和额度，也能给用户发放各自的 API 密钥。

这个模板在你的域名后面运行 CoAI，搭配 MySQL 数据库和 Dragonfly 缓存。网站启动之前，root 账号就已设好自动生成的密码，注册也已关闭。

## 开始使用

1. 在 Zeabur 开源版打开 `coai` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**，就是你在安装表单填写的域名，例如 `coai.example.com`。
2. 以 `root` 登录。密码是 `root-password` 的值。值从 `coai` 服务获取：打开**变量**，点击 `ROOT_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret coai-secrets -o jsonpath='{.data.root-password}' | base64 -d
   ```

3. 打开后台管理，为每家模型服务商添加渠道。详见“配置”。

机密 `coai-secrets` 里还有签署登录令牌的 `secret`，以及 Dragonfly 缓存的密码 `redis-password`。机密 `coai-mysql-app` 里的 `password` 是 MySQL 用户 `coai` 的密码。日常使用不需要它们。

## 配置

### 添加模型服务商

以 `root` 登录，打开**后台管理** → **渠道设置**。用服务商的 API 密钥和它提供的模型新建渠道。各服务商的配置方式请看 [CoAI 文档](https://coai.dev/docs)。

### 开放用户注册

模板关闭了注册，所以只有 root 创建的账号能登录。要开放注册，到**后台管理** → **系统设置** → **站点设置**关掉**暂停注册**。想发送验证邮件，也要在同一页填好 **SMTP 发件设置**。

### 修改 root 密码

模板只在第一次启动时设置一次 `root-password`。之后修改机密不会改到密码。请登录后在 CoAI 里修改。

### 备份与恢复

- `coai-mysql`：用户、会话和配额所在的 `coai` 库。
- 卷 `coai-data`：`/config/config.yaml` 保存管理设置和渠道密钥，用户上传的文件在 `/storage` 下。
- Secret `coai-secrets`：登录令牌依赖原来的 `secret`。
- Secret `coai-mysql-app`：`password` 不匹配时，`coai` 无法连接 MySQL。

无需备份 `coai-dragonfly` 缓存。

备份期间先停止 CoAI，确保文件和数据库的内容一致：

1. 进入 `coai` 的**设置** → **备份**，点击**备份这个磁盘**。这需要先安装 K8up，配置一次即可。详见[配置磁盘备份](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/volumes/#配置磁盘备份)。
2. 进入服务的**设置** → **副本与资源**，将**副本数**设为 0，或运行 `kubectl -n <namespace> scale statefulset/coai --replicas=0`。等服务停止后再继续。
3. 打开 `coai-mysql`，点击**更多** → **导出**。
4. 在磁盘旁点击**立即备份**。检查并应用更改。等磁盘显示**成功**。
5. 全部备份完成后，将**副本数**改回 1。

`config.yaml` 里有渠道的 API 密钥。请妥善保管备份。数据库和磁盘的定时备份在不同时间运行，内容可能对不上。

恢复后找一段已有的会话，确认附件可以下载。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `coai` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。数据库和缓存都能连接之后，副本才会启动。副本没有就绪时，打开**部署记录**，切换到**事件**。事件显示 `OOMKilled` 表示服务内存不足，请到**设置** → **计算资源**调高**内存上限**。域名或证书一直停在等待中，请看域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### root 无法登录

设置容器在每个数据卷上只会设置一次密码。如果你在 CoAI 里改过密码，请用改过的那个。忘记密码时，在 `coai` 服务打开终端，执行 `/chat root <新密码>`，密码长度为 6 到 36 个字符。

### 模型没有响应

在**后台管理** → **渠道设置**打开该渠道，确认它已启用并列出了这个模型。再到 `coai` 服务的**日志**标签页找服务商返回的错误。
