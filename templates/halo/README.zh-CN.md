## 简介

[Halo](https://github.com/halo-dev/halo) 是建站与博客系统，有主题和插件。这个模板在你的域名后面运行 Halo，搭配 PostgreSQL 数据库。

## 开始使用

1. 在 Zeabur 开源版打开 `halo` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，例如 `halo.example.com`。访客在这里看到站点，管理后台在 `/console`。
2. 第一次启动时会创建超级管理员 `admin`，不会出现初始化向导。获取它的密码。打开**变量**，点击 `HALO_SECURITY_INITIALIZER_SUPERADMINPASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `halo-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret halo-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 打开 `https://halo.example.com/console`，用 `admin` 和这个密码登录，再到后台修改密码。

## 配置

### 安装主题

在后台打开“主题”，再点右上角的“主题管理”。你可以从内置的应用市场安装主题、上传主题压缩包，或通过链接下载。安装后选中主题，再点“启用”。详见 [主题](https://docs.halo.run/guide/use/themes)。

### 备份与恢复

- `halo-db`：文章和站点配置。
- 卷 `halo-data`（`/var/lib/halo`）：附件、插件和主题。
- Secret `halo-secrets`：`admin-password` 用于初始登录。改过密码后还要另存当前的管理员密码。

Halo 运行时也可以在后台打开“备份”，点击“创建备份”。请将 `/var/lib/halo/backups` 里的文件另存到卷外。

浏览器上传失败时，用 kubectl 将文件复制到 `backups`，再[从 Halo 后台恢复](https://docs.halo.run/guide/use/backup)。

```sh
kubectl -n <namespace> cp ./<backup file> halo-0:/var/lib/halo/backups/
```

恢复后查看一篇文章的附件和主题。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `halo` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

不用 Zeabur 开源版时，用 `kubectl -n <namespace> logs statefulset/halo` 查看日志，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 查看事件。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
