## 简介

[Caddy](https://caddyserver.com/) 是网页服务器，也能当反向代理。

这个模板在你的域名后面运行一个 Caddy。它对每个请求都只回一行纯文本，不提供任何文件。HTTPS 由集群的 ingress 处理，所以 Caddy 的自动 HTTPS 和管理 API 都已关闭。要改变它的行为，请编辑 ConfigMap 里的 Caddyfile。

## 开始使用

1. 在 Zeabur 开源版打开 `caddy` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `caddy.example.com`。
2. 页面会显示 `Hello from Caddy deployed on Zeabur OSS!` 这行文字。不需要登录，模板也不会创建任何机密。
3. 要提供其他内容，请见“配置”。

## 配置

### 改变 Caddy 的行为

整份 Caddyfile 都在 ConfigMap `caddy` 的 `Caddyfile` 这个键里。Caddy 只在启动时读取它。打开项目的**对象**页面，打开 ConfigMap `caddy`，切换到 YAML 视图，点击**编辑**修改，检查后应用。再点击 `caddy` 服务页面顶部的**重启**。

根文件系统是只读的。请保留含有 `admin off` 和 `auto_https off` 的全局选项块，以及站点地址 `:8080` 和后面的大括号。`health.caddyfile` 这个键在端口 2020 响应健康检查，请不要改动，自己的站点也请用别的端口。详见 Caddy 文档的 [The Caddyfile](https://caddyserver.com/docs/caddyfile)。

### 把请求转给另一个服务

把 `respond` 那一行，换成指向同一个命名空间里某个 Service 的 `reverse_proxy`：

```caddyfile
:8080 {
  reverse_proxy my-app:3000
}
```

详见 Caddy 文档的 [reverse_proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy)。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `caddy` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本已就绪，而 Caddy 会转发请求时，请检查它转发到的服务。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 编辑后新的 Pod 起不来

Caddyfile 有错时，Caddy 不会启动。新的 Pod 就绪之前，旧的 Pod 会继续提供服务，所以网站不会中断。打开 `caddy` 服务的**日志**标签页，用顶部的选择器选新的副本，看 Caddy 记录的错误。在**对象**页面修正 ConfigMap，再点击一次**重启**。`caddy validate` 的用法见 Caddy 文档的 [Command line](https://caddyserver.com/docs/command-line#caddy-validate)。
