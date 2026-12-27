## 简介

[GlitchTip](https://glitchtip.com/) 收集应用的错误。它使用 Sentry 的 SDK，已经接入 Sentry 的应用只要换一个地址。相同的错误会合并成一个问题，也能看到较慢的请求，还能检查网站是否正常。

这个模板在你的域名后面运行一个 GlitchTip，带有自己的 PostgreSQL 数据库，由 CloudNativePG Operator 管理，在项目里显示为 `glitchtip-db`。管理员账号一开始就有，外人不能注册。

## 开始使用

1. 在 Zeabur 开源版打开 `glitchtip` 服务。**概览**显示副本已就绪，GlitchTip 就可以使用了。第一次启动要等数据库准备好，大约一到两分钟。域名在**网络**标签页的**公开域名**中。
2. 获取管理员的密码。打开**变量**标签页，点击 `ADMIN_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `glitchtip-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret glitchtip-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 打开域名，用安装时填的邮箱和这个密码登录。
4. 创建组织，名称可以用公司名称，再到 **Projects** 创建项目。点击 **New team** 为项目创建团队，并选择应用的平台。接着 GlitchTip 会显示应用要用的地址，也就是 DSN：

   ```
   https://<key>@glitchtip.example.com/1
   ```

5. 把 DSN 交给应用的 Sentry SDK。以 Node.js 为例：

   ```sh
   npm install @sentry/node
   ```

   ```js
   const Sentry = require("@sentry/node");

   Sentry.init({ dsn: process.env.SENTRY_DSN });
   Sentry.captureException(new Error("Hello from my app"));
   ```

   在应用的变量里，把 `SENTRY_DSN` 设为这个 DSN。几秒后就能在 **Issues** 看到这个错误。

其他语言请看 [SDK 文档](https://glitchtip.com/sdkdocs)。

## 配置

### 用邮件接收通知

设置发信服务器之前，GlitchTip 不会发邮件。打开 `glitchtip` 服务的**变量**标签页，加入这些变量，值换成发信服务给你的资料：

```sh
EMAIL_HOST=smtp.example.com
EMAIL_PORT=587
EMAIL_USE_TLS=true
EMAIL_HOST_USER=your-user
EMAIL_HOST_PASSWORD=your-password
DEFAULT_FROM_EMAIL=glitchtip@example.com
```

使用端口 465 时，把 `EMAIL_USE_TLS=true` 换成 `EMAIL_USE_SSL=true`。接着到项目的设置添加通知。

### 添加其他人

注册是关闭的，所以要先创建账号。打开域名的 `/admin/`，点击 **Users** 旁的 **Add**，填入邮箱和密码。再点击 **Organization users** 旁的 **Add**，选择用户、你的组织和角色。对方马上就能登录。

### 调整事件保留多久

GlitchTip 会在 90 天后删除事件。要修改，加入变量 `GLITCHTIP_RETENTION_DAYS`，例如 `30`。

### 备份与恢复

- `glitchtip-db`：项目、问题、任务队列和缓存都在 `glitchtip` 库中。
- 卷 `glitchtip-uploads`（`/code/uploads`）：用户上传的文件。
- Secret `glitchtip-secrets`：需要原来的 `secret-key` 验证已有签名。

还原数据库之前不要启动 `glitchtip`，否则初始化程序可能会在空库里创建管理员。

恢复后用已有账号进入项目，查看之前的问题和上传文件。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### GlitchTip 收不到错误

确认应用的 DSN 跟项目设置里的一样，而且地址是你的域名。从运行应用的机器打开 `https://<你的域名>/_health/`，应该会看到 `ok`。运行完就结束的程序要等 SDK 发送完，例如 `await Sentry.flush(2000)`。

### 安装后一直没有就绪

GlitchTip 会等数据库准备好。打开项目里的 `glitchtip-db`，确认**概览**显示已就绪。

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `glitchtip` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
