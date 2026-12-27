## 简介

[Grafana](https://grafana.com/oss/grafana/) 把指标、日志和其他数据做成仪表盘与告警。数据来自你连接的数据源，例如 Prometheus、Loki 或 SQL 数据库。

这个模板在你的域名后面运行一个 Grafana，并附带专属的 PostgreSQL 数据库。公开注册已关闭，第一次启动时会建好名为 `admin` 的管理员账号。

## 开始使用

1. 在 Zeabur 开源版打开 `grafana` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `grafana.example.com`。
2. 以 `admin` 登录。密码从 `grafana` 服务获取：打开**变量**，点击 `GF_SECURITY_ADMIN_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `grafana-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret grafana-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. 登录后在 Grafana 里改密码。Grafana 只在创建账号时读取这个机密，之后改机密不会改变密码。
4. 打开 **Connections**，再打开 **Data sources**。你在安装表单填的服务都已经在这里。选一个，点击页面底部的 **Test**，确认 Grafana 能连上。要看数据，打开 **Explore**，在上方选那个服务。
5. 想加别的服务，在同一页点击 **Add new data source**。每个模板的说明都写了要选的类型、地址和密码。

## 配置

### 修改安装表单加入的数据源

Grafana 每次启动时，都会从 ConfigMap `grafana-datasources` 读取这些数据源，所以不能在它的网页上修改。打开项目的**对象**页面，打开这个 ConfigMap，切换到 YAML 视图，点击**编辑**。每个文件是一个数据源。修改内容，或删掉文件来移除数据源，检查后应用。再点击 `grafana` 服务页面顶部的**重启**。详见 Grafana 文档的 [Provision Grafana](https://grafana.com/docs/grafana/v13.3/administration/provisioning/)。

### 保管加密密钥

Grafana 用 `grafana-secrets` 里 `secret-key` 的密钥，加密数据源和告警联系点的密码与令牌。请自己留一份备份。机密丢了的话，Grafana 就读不回这些内容，要重新输入。

### 创建服务账号令牌

打开 **Administration**，再打开 **Users and access**，然后是 **Service accounts**。创建账号后选中它，点击 **Add service account token**。把令牌当作 Bearer 令牌发送：

```sh
curl -H "Authorization: Bearer <token>" https://grafana.example.com/api/search
```

详见 Grafana 文档的 [Service accounts](https://grafana.com/docs/grafana/v13.3/administration/service-accounts/)。

### 备份数据

Grafana 把仪表盘、用户和设置存在 `grafana-db` 数据库，没有往卷里放任何东西。在项目中打开 `grafana-db` 数据库。到**备份**配置 S3 备份。想直接拿到文件，点击**更多** → **导出**。详见 Zeabur 开源版文档的[配置 S3 备份](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#配置-s3-备份)和[下载数据库转储文件](https://oss.zeabur.com/zh-CN/docs/zeabur/deploy/databases/#下载数据库转储文件)。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `grafana` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 插件目录是空的，或插件装不上

模板关闭了插件安装，所以 Grafana 不会下载插件。要用插件的话，自己构建一个包含该插件的镜像，让 `grafana` 服务改用它。

### Grafana 无法启动

如果你选的 VictoriaMetrics 或 VictoriaTraces 还没有密码，Pod 会显示 `CreateContainerConfigError`。打开**部署记录**，在**事件**里查看机密变量的名称。如果安装时填的服务名是 `metrics`，请检查当前项目里有没有 `metrics-auth`。机密变量有了 `password`，Grafana 就会自动启动。

### 连不上数据源

Grafana 是从服务器去连数据源，不是从你的浏览器。请用 `grafana` Pod 能访问的地址，例如同一个项目里其他服务的集群内地址。详见 Grafana 文档的 [Configure data sources](https://grafana.com/docs/grafana/v13.3/datasources/)。
