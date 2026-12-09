## 简介

[Listmonk](https://listmonk.app/) 是电子报与邮件列表管理工具。你可以撰写活动邮件，发给订阅者列表，并跟踪打开和点击。Listmonk 以 AGPL-3.0 许可发布。

这个模板在你的域名后面运行一个 Listmonk，并附带专属的 PostgreSQL 数据库。上传的图片和文件放在 5 GiB 的卷上。设置数据库时会建好名为 `admin` 的管理员账号。

## 开始使用

1. 在 Zeabur 开源版打开 `listmonk` 服务。**概览**显示副本已就绪，服务就启动好了。第一次启动要先设置数据库，会多等几分钟。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `news.example.com`。
2. 打开 `https://<你的域名>/admin`，以 `admin` 登录。密码从 `listmonk` 服务获取：打开**变量**，在**来自配置文件和机密变量**中点击 `listmonk-secrets`，再点击 `admin-password` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `listmonk-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret listmonk-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 登录后在 Listmonk 里改密码。模板只在第一次创建账号，之后改机密不会改变密码。
4. 打开 **Settings** → **General**，把 **Root URL** 设为 `https://<你的域名>`。Listmonk 会把这个地址放进邮件和订阅页面的链接。

## 配置

### 设置电子邮件

Listmonk 默认没有邮件服务器，添加之前，活动邮件发不出去。打开 **Settings** → **SMTP**，填入邮件服务商的主机和登录信息，再发一封测试邮件。详见 Listmonk 文档的 [Mail servers](https://listmonk.app/docs/configuration/#smtp)。

### 备份数据

Listmonk 把订阅者、列表和活动存在 `listmonk-db` 数据库。在项目中打开 `listmonk-db`，到**备份**配置 S3 备份。想直接拿到文件，点击**更多** → **导出**。上传的文件放在卷 `listmonk-uploads` 上，挂载在 `/listmonk/uploads`。用 `listmonk` 服务的**文件**标签页复制。文件夹很大时，改用 kubectl。`kubectl -n <namespace> get pods` 会列出副本名称：

```sh
kubectl -n <namespace> cp <replica>:/listmonk/uploads ./listmonk-uploads
```

详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `listmonk` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
