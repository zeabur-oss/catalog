## 简介

[SimpleHub](https://github.com/jwy87/SimpleHub) 是管理 AI API 中转站的仪表板，支持 New API、Veloera、DoneHub、VOAPI 等平台。它会定时检查每个站点的余额和模型列表、执行每日签到，并在模型变动时发邮件通知你。界面是简体中文。

这个模板在你的域名后面运行 SimpleHub，SQLite 数据库放在卷上。管理员账号会在第一次启动时建好，也没有注册功能。

## 开始使用

1. 在 Zeabur 开源版打开 `simplehub` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**，就是你在安装表单填写的域名，例如 `simplehub.example.com`。
2. 用你在安装表单填写的管理员邮箱登录。密码是 `admin-password` 的值。值从 `simplehub` 服务获取：打开**环境变量**，在**来自配置文件和机密变量**点击 `simplehub-secrets`，再点 `admin-password` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl：

   ```sh
   kubectl -n <namespace> get secret simplehub-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 添加你的中转站。详见“配置”。

机密 `simplehub-secrets` 里还有签署登录令牌的 `jwt-secret`，以及加密数据库里站点凭据的 `encryption-key`。日常使用不需要它们。不要修改 `encryption-key`，否则 SimpleHub 读不到已保存的凭据。

## 配置

### 添加站点

点击添加站点的按钮，填入站点网址、类型，以及该站点的访问令牌或 API 密钥。把站点分类后可以一起检查。在定时设置里设置全局检查时间。定时的时间默认是中国标准时间（UTC+8）。

### 邮件通知

SimpleHub 通过 [Resend](https://resend.com/) 发送邮件。在邮件设置填入 Resend API 密钥和收件地址。

### 修改管理员密码

SimpleHub 没有修改密码的页面。先把 `simplehub-secrets` 的 `admin-password` 改成新值，重启服务，再到 `simplehub` 服务打开终端执行：

```sh
node -e 'const b=require("bcryptjs");const{PrismaClient}=require("@prisma/client");const p=new PrismaClient();b.hash(process.env.ADMIN_PASSWORD,10).then(h=>p.user.update({where:{email:process.env.ADMIN_EMAIL},data:{passwordHash:h}})).then(()=>console.log("updated")).finally(()=>p.$disconnect())'
```

命令会输出 `updated`。

### 备份数据

SimpleHub 把 SQLite 数据库放在卷 `simplehub-data` 上，挂载在 `/app/data`。用 `simplehub` 服务的**文件**标签页复制 `/app/data`，并把 `encryption-key` 和副本一起保存，因为里面的站点凭据是用这把密钥加密的。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `simplehub` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 无法登录

账号只会在第一次启动时，用当时的邮箱和密码创建。之后改过 `admin-password` 的话，请执行“修改管理员密码”里的命令。

### 站点检查失败

打开站点，查看上次检查的请求详情和错误。确认网址、站点类型和令牌。站点只能通过代理连接时，在站点上设置代理。
