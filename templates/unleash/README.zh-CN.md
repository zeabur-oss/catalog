## 简介

[Unleash](https://www.getunleash.io/) 是功能开关服务器。把新功能的代码包在开关里，之后在网页上就能对部分或全部用户打开或关闭，不用重新部署。

这个模板在你的域名上运行 Unleash 的开源版，数据存在 PostgreSQL。安装完成时，管理员账号和两个 API 令牌都已经建好。

## 开始使用

1. 在 Zeabur 开源版打开 `unleash` 服务。**概览**显示副本已就绪，服务器就启动好了。域名在**网络**标签页的**公开域名**，例如 `unleash.example.com`。
2. 获取管理员密码。打开**变量**，点击 `UNLEASH_DEFAULT_ADMIN_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `unleash-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret unleash-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```
3. 打开域名并登录。**Email** 栏填 `admin`，这一栏也接受用户名。
4. 点击 **Create flag manually**，名称填 `new-checkout`，再点击 **Create flag**。打开这个开关的页面，启用 **development** 旁的按钮。
5. 获取应用要用的令牌。打开 `https://unleash.example.com/admin/api`，复制类型是 **BACKEND** 的那一个。令牌开头是 `default:development.`，所以读到的是 `development` 环境的开关。
6. 连接同一个项目里的应用。打开应用的**变量**，点击**编辑**，把下面几行粘贴到名称栏：

   ```dotenv
   UNLEASH_URL=http://unleash:4242/api/
   UNLEASH_TOKEN=<刚才复制的令牌>
   ```

   以 Node.js 为例，先运行 `npm install unleash-client`，再读取开关：

   ```js
   const { startUnleash } = require('unleash-client');

   startUnleash({
     url: process.env.UNLEASH_URL,
     appName: 'my-app',
     customHeaders: { Authorization: process.env.UNLEASH_TOKEN },
   }).then((unleash) => {
     console.log(unleash.isEnabled('new-checkout'));
   });
   ```

   运行后会输出 `true`。其他语言的用法见 Unleash 文档的 [SDK overview](https://docs.getunleash.io/sdks)。

项目外的应用改用 `https://unleash.example.com/api/`，令牌相同。

## 配置

### 在浏览器里使用开关

浏览器和移动应用要用类型是 **FRONTEND** 的令牌，因为访客能看到它。地址是 `https://unleash.example.com/api/frontend/`。详见 Unleash 文档的 [Front-end API](https://docs.getunleash.io/concepts/front-end-api)。

### 用在生产环境

每个开关在 `development` 和 `production` 可以分别启用。安装时创建的两个令牌只会读 `development`。线上的应用需要另一个令牌：打开 `https://unleash.example.com/admin/api`，点击 **New API token**，在 **Environment** 选择 `production`。

### 修改密码、添加成员

到 `https://unleash.example.com/profile/change-password` 修改密码。`unleash-secrets` 里的值只在创建账号时使用，不会跟着改变。

要添加成员时，点击上方的 **Invite**，再点击 **Create invite link**。想自己指定角色，就点击 **Add new user**。设置 `EMAIL_` 开头的变量之前，Unleash 不会发送邮件，请自己把链接发给对方。详见 Unleash 文档的 [Configure Unleash](https://docs.getunleash.io/deploy/configuring-unleash#configure-an-email-server)。

### 备份数据

开关、用户和令牌都在 `unleash-db` 数据库。在项目里打开 `unleash-db`，在**备份**设置 S3 备份。想下载成文件，点击**更多** → **导出**。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `unleash` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。第一次启动要等数据库，大约一分钟。副本没有就绪时，打开**部署记录**，切换到**事件**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

不用 Zeabur 开源版时，用 `kubectl -n <namespace> logs deployment/unleash` 查看日志，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 查看事件。

### 应用一直读到 false

先确认开关在令牌的环境里已经启用，环境名称是令牌里 `:` 和 `.` 中间的词。SDK 每隔几秒才查询一次，新的值不会马上出现。SDK 的日志出现 401 时，表示令牌不完整或已经删除，请到 `https://unleash.example.com/admin/api` 重新复制。
