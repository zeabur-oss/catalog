## 简介

[Uptime Kuma](https://github.com/louislam/uptime-kuma) 监视你的服务，挂掉时通知你，也能发布状态页面。

这个模板在你的域名后面运行一个 Uptime Kuma，数据存在卷里。

## 开始使用

1. 在 Zeabur 开源版打开 `uptime-kuma` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**，也就是你在安装表单填的域名。
2. 获取 `admin` 账号的密码。打开 `uptime-kuma` 服务的**变量**标签页，点击 `INITIAL_ADMIN_PASSWORD` 旁的眼睛图标就能看到。不用 Zeabur 开源版的话，用 kubectl 读取：

   ```sh
   kubectl -n <namespace> get secret uptime-kuma-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 打开域名，用 `admin` 和这个密码登录，再在 Uptime Kuma 里修改密码。如果是从旧版模板升级，请继续用原来的账号登录。
4. 添加你的第一个监控项。

## 配置

### 监控项挂掉时收到通知

在设置里添加通知，再应用到你的监控项。Uptime Kuma 支持许多通知服务，Apprise 还能再多接一批。详见 [Notification Methods](https://uptime.kuma.pet/docs/Notification-Methods)。

### 发布状态页面

状态页面是给普通用户看的。它会把结果缓存 5 分钟，所以更新比仪表盘慢。详见 [Status Page](https://uptime.kuma.pet/docs/Status-Page)。

### 备份与恢复

- 卷 `uptime-kuma-data`（`/app/data`）：监控项、历史记录和通知配置。
- Secret `uptime-kuma-secrets`：`admin-password` 用于初始登录。改过密码后还要另存当前的管理员密码。

先停止 Uptime Kuma，避免运行中复制 SQLite 导致数据不一致。恢复的副本先禁用对外通知。

恢复后核对一个监控项及其历史记录，再启用通知。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `uptime-kuma` 服务，确认**概览**显示副本已就绪，再看**日志**标签页。副本一直重启时，打开**部署记录**，切换到**事件**。如果事件显示 `OOMKilled`，到**设置** → **计算资源**调高**内存上限**。详见[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

如果你用 kubectl 升级，而之前从没有人设置过 Uptime Kuma，也要应用新的 Secret `uptime-kuma-secrets`。缺少这个 Secret，容器会一直重启。

域名或证书一直处于等待中时，看[添加公开域名与 HTTPS](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)的“遇到问题”。

### Ping 监控失败

Ping 监控用的是不需特权的 ICMP socket，容器没有 `NET_RAW` 权限。Ping 能不能用，要看集群网络怎么处理 ICMP。Ping 不通的地方，改用 HTTP、TCP 或 DNS 监控。

### 忘记密码

点服务页顶部的**终端**，运行重置命令，再按提示操作：

```sh
npm run reset-password
```

不用 Zeabur 开源版时，用 kubectl 运行：

```sh
kubectl -n <namespace> exec -it uptime-kuma-0 -- npm run reset-password
```

详见[Reset Password via CLI](https://uptime.kuma.pet/docs/Reset-Password-via-CLI)。
