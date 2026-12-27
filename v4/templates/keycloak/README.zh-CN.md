## 简介

[Keycloak](https://www.keycloak.org/) 是登录服务器。应用把用户带到 Keycloak 登录，账号、密码、一次性验证码和登录状态都由它管理。支持 OpenID Connect、OAuth 2.0 和 SAML。

这个模板在你的域名上以生产模式运行一台 Keycloak，数据存在 PostgreSQL。安装完成时管理员账号已经建好。用户不多时，Keycloak 大约使用 700 MiB 内存。

## 开始使用

1. 在 Zeabur 开源版打开 `keycloak` 服务。**概览**显示副本已就绪，服务器就启动好了。第一次启动要准备服务器和数据库，需要一到两分钟。域名在**网络**标签页的**公开域名**，例如 `auth.example.com`。
2. 获取管理员密码。打开**变量**，点击 `KC_BOOTSTRAP_ADMIN_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `keycloak-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret keycloak-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```
3. 打开域名，用 `admin` 和这个密码登录。
4. 为你的用户创建一个 realm，也就是一套独立的账号和设置。点击 **Manage realms**，再点击 **Create realm**，名称填 `myapp`，点击 **Create**。原有的 `master` 只给 Keycloak 的管理员使用。
5. 添加用户。点击 **Users**，再点击 **Create new user**，填用户名后点击 **Create**。到 **Credentials** 标签页点击 **Set password** 设置密码，对方第一次登录时会换成自己的密码。
6. 登记你的应用。点击 **Clients**，再点击 **Create client**，**Client ID** 填 `web`，点击 **Next**。打开 **Client authentication**，点击 **Next**，在 **Valid redirect URIs** 填应用的网址，例如 `https://www.example.com/*`，最后点击 **Save**。**Client Secret** 在 **Credentials** 标签页。
7. 把这些值填进应用。变量名取决于应用或它用的库：

   ```dotenv
   OIDC_ISSUER=https://auth.example.com/realms/myapp
   OIDC_CLIENT_ID=web
   OIDC_CLIENT_SECRET=<Client Secret>
   ```

还没有应用时，可以打开 `https://auth.example.com/realms/myapp/account`，用刚才的用户试着登录。

## 配置

### 换掉临时管理员

`admin` 只适合第一次设置时使用，所以 Keycloak 会在页面上方显示警告。请创建自己的管理员：

1. 点击 **Manage realms**，选择 `master`。点击 **Users**，再点击 **Add user** 创建账号，并在 **Credentials** 标签页设置密码。
2. 到 **Role mapping** 标签页，点击 **Assign role** → **Realm roles**，勾选 `admin`，点击 **Assign**。
3. 退出登录，改用新账号登录，再删除用户 `admin`。

`keycloak-secrets` 里的值只用来创建第一个账号，重启后 `admin` 不会再出现。

### 发送邮件

重置密码和验证邮箱都需要邮件服务器。在你的 realm 打开 **Realm settings** → **Email** 填写。详见 Keycloak 文档的 [Configuring email for a realm](https://www.keycloak.org/docs/latest/server_admin/#_email)。

### 修改服务器选项

在**变量**标签页添加变量就能修改选项，例如 `KC_LOG_LEVEL`。修改 `KC_FEATURES` 这类构建选项时，Keycloak 下次启动会重新准备，多花大约 20 秒。详见 Keycloak 文档的 [All configuration](https://www.keycloak.org/server/all-config)。

### 备份数据

realm、用户和设置都在 `keycloak-db` 数据库。在项目里打开 `keycloak-db`，在**备份**配置 S3 备份。想下载成文件，点击**更多** → **导出**。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `keycloak` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。过了几分钟还没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled` 时，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

不用 Zeabur 开源版时，用 `kubectl -n <namespace> logs deployment/keycloak` 查看日志，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 查看事件。

### Keycloak 显示“Invalid parameter: redirect_uri”

应用发送的网址不在 client 的 **Valid redirect URIs** 里。从地址栏复制 `redirect_uri` 的值，加进去就可以。

### 应用因为 issuer 不符而拒绝令牌

issuer 一律是 `https://<你的域名>/realms/<realm>`，同一个项目里的应用也一样，不要填 `http://keycloak:8080`。改过服务的域名后，请把变量 `DOMAIN` 改成新的域名。
