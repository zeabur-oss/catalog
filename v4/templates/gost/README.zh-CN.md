## 简介

[GOST](https://gost.run/en/) 是代理服务器。应用程序和工具把流量交给它转发，网站看到的就是你服务器的地址。

这个模板运行一个 GOST，提供两个共用密码的代理：端口 `8080` 是 HTTP 代理，也能转发 HTTPS；端口 `1080` 是 SOCKS5 代理。你开放端口之前，只有集群内能访问。

## 开始使用

1. 在 Zeabur 开源版打开 `gost` 服务。**概览**显示副本已就绪，代理就可以使用了。
2. 获取密码。打开**变量**，点击 `PROXY_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `gost-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret gost-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

   用户名固定是 `proxy`。

3. 让同一个项目里的应用程序通过代理联网。许多应用程序会读取下面这些环境变量，请添加到应用程序的**变量**，并把 `<password>` 换成你的密码：

   ```sh
   HTTP_PROXY=http://proxy:<password>@gost:8080
   HTTPS_PROXY=http://proxy:<password>@gost:8080
   NO_PROXY=localhost,127.0.0.1,.svc,.cluster.local
   ```

   `HTTPS_PROXY` 的开头也是 `http://`，应用程序到 HTTPS 网站之间的内容仍然是加密的。应用程序用到的其他服务名称，例如 `postgresql-rw`，也要加进 `NO_PROXY`。curl 等工具只认小写的 `http_proxy`。

4. 应用程序要你填写 SOCKS5 代理时，主机填 `gost`，端口填 `1080`，用户填 `proxy`，再填密码。只有一个输入框时，填这个地址：

   ```text
   socks5h://proxy:<password>@gost:1080
   ```

   用 `socks5h` 时，由代理查询网站的 DNS；用 `socks5` 时，由应用程序自己查询。

## 配置

### 从自己的电脑使用代理

打开 `gost` 服务的**网络**，在**连接地址**点击**开放端口**，HTTP 选 `8080`，SOCKS5 选 `1080`，检查后应用。新的地址出现后，按你开放的端口选一个命令测试：

```sh
curl -x http://proxy:<password>@<地址>:8080 https://ifconfig.me
curl -x socks5h://proxy:<password>@<地址>:1080 https://ifconfig.me
```

返回的内容就是网站看到的地址。客户端发送密码时没有加密，所以请在防火墙限制谁能连进来，不再需要时就关闭端口。详见 Zeabur 开源版文档的[将端口开放到互联网](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/networking/#将端口开放到互联网)。

### 更改密码

打开 `gost` 服务的**变量**，点击**编辑**，再点击 `PROXY_PASSWORD` 下方的**到机密变量修改**。填入新的 `password`，点击**加入变更**，再点击**保存**。在弹出的窗口点击**一并重启**，然后应用变更。密码会放在网址里，所以只能用英文字母、数字、`-` 和 `_`。使用代理的应用程序也要一起更新密码。

### 拦截某个地址范围

代理能访问项目里的其他服务。要拦截某个范围，打开 `gost` 服务的**设置**，切换到 **YAML**，在两个 `-L` 参数后面加上 `?bypass=` 和地址范围，例如 `-L=http://proxy:$(PROXY_PASSWORD)@:8080?bypass=10.0.0.0/8,192.168.0.0/16`，检查后应用。这里检查的是客户端请求的地址，指向私有地址的域名仍然能通过。详见 [Bypass](https://gost.run/en/concepts/bypass/)。

## 故障排除

### 代理返回 407，或客户端显示验证错误

用户名或密码错误，或者没有填写。用户名是 `proxy`，密码请重新复制一次，前后不要有空格。

### 应用程序没有经过代理

有些应用程序不会读取 `HTTP_PROXY` 和 `HTTPS_PROXY`，请在应用程序里找代理设置。每次连接都会在 `gost` 的**日志**标签页留下记录，可以用来确认应用程序有没有经过代理。

### 应用程序连不上项目里的其他服务

应用程序可能把这些流量也发到代理了。把服务名称加进应用程序的 `NO_PROXY`，再重启应用程序。
