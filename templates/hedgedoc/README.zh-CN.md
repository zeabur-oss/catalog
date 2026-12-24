## 简介

[HedgeDoc](https://hedgedoc.org/) 是在浏览器里写 Markdown 笔记的编辑器。多个人可以同时写同一份笔记，写完用一个链接就能分享成网页。

这个模板在你的域名上运行 HedgeDoc，笔记存在 PostgreSQL，上传的图片放在卷上。安装完成时你的账号已经建好，访客不能自行注册。

## 开始使用

1. 在 Zeabur 开源版打开 `hedgedoc` 服务。**概览**显示副本已就绪，网站就启动好了。域名在**网络**标签页的**公开域名**，例如 `docs.example.com`。
2. 获取你的密码。打开**变量**，点击 `FIRST_USER_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `hedgedoc-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret hedgedoc-secrets -o jsonpath='{.data.password}' | base64 -d
   ```
3. 打开域名，点击**登录**，输入安装时填的邮箱和这个密码。
4. 点击**新建笔记**，在左半边开始写，例如：

   ```markdown
   # 团队手册

   欢迎加入。
   ```

   右半边会显示结果。内容会边写边保存。
5. 点击上方的**发表**。打开的页面就是分享用的网页，网址可以发给任何人。

新笔记只要有链接就能阅读，有账号的人都能编辑。想调整的话，点击笔记右上角的 **EDITABLE**，选择谁能阅读和编辑。

## 配置

### 添加成员

打开 `hedgedoc` 服务，点击页面上方的**终端**，运行下面的命令，邮箱换成对方的：

```sh
bin/manage_users --add alice@example.com
```

出现提示时输入一个密码，再自己发给对方，因为 HedgeDoc 不会发邮件。对方马上就能登录。不用 Zeabur 开源版时，在命令前面加上 `kubectl -n <namespace> exec -it deployment/hedgedoc --`。

### 修改密码

HedgeDoc 没有修改密码的页面。请在**终端**运行这个命令，再输入新密码：

```sh
bin/manage_users --reset you@example.com
```

`hedgedoc-secrets` 里的值只用来创建第一个账号，重启后不会变回旧密码。要删除账号，用 `bin/manage_users --del`。

### 用 GitHub、Google 或公司账号登录

HedgeDoc 也支持 GitHub、GitLab、Google、LDAP、SAML 和 OAuth 2.0 登录。在**变量**标签页添加对应的变量就能使用。详见 HedgeDoc 文档的 [Configuration](https://docs.hedgedoc.org/configuration/)。

### 备份数据

笔记和账号都在 `hedgedoc-db` 数据库。在项目里打开 `hedgedoc-db`，在**备份**配置 S3 备份。想下载成文件，点击**更多** → **导出**。上传的图片在卷 `hedgedoc-uploads`，数据库备份不包含这些图片。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `hedgedoc` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。第一次启动要等数据库，大约一分钟。副本没有就绪时，打开**部署记录**，切换到**事件**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

不用 Zeabur 开源版时，用 `kubectl -n <namespace> logs deployment/hedgedoc` 查看日志，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 查看事件。

### 登录时出现“Invalid email or password”

第一个账号的邮箱是安装时填的那一个。改过密码之后，`hedgedoc-secrets` 里的密码就不能用了，请照上面的方法用 `bin/manage_users --reset` 重设。

### 页面样式错乱，或编辑器连不上

HedgeDoc 用变量 `CMD_DOMAIN` 生成链接，只能在那个域名使用。改过服务的域名后，请到**变量**标签页把 `CMD_DOMAIN` 改成新的域名。
