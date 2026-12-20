## 简介

[Excalidraw](https://excalidraw.com/) 是在浏览器里画手绘风格图表的白板。画好后可以保存为文件，或导出为图片。

这个模板在你的域名后面运行一个 Excalidraw。它只提供静态文件，不存储任何东西，也没有登录，所以任何打开域名的人都能画图。图都留在访客自己的浏览器里。

## 开始使用

1. 在 Zeabur 开源版打开 `excalidraw` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**，就是你在安装表单填的域名，例如 `excalidraw.example.com`。
2. 打开域名就能开始画。用菜单把图保存为 `.excalidraw` 文件，或导出为图片。

## 配置

### 图存在哪里

Excalidraw 把当前的图存在浏览器的本地存储。访客清除网站数据后就会丢失，重要的图请保存为文件。

### Excalidraw 自己托管的服务

发布的镜像是用 excalidraw.com 的配置构建的。实时协作、分享链接和图形库浏览，会让访客的浏览器连到 Excalidraw 托管的服务器，例如 `oss-collab.excalidraw.com` 和 `json.excalidraw.com`。模板无法更改这些地址。绘图、保存为文件和导出都不会用到它们。

### 镜像版本

Excalidraw 在 Docker Hub 只发布 `latest` 这个标签。模板用摘要固定镜像，有新摘要时，Renovate 会开 pull request 提议更新。

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `excalidraw` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 画的图不见了

图存在画它的那个浏览器里。请用同一个浏览器和用户配置文件打开域名。保存为文件的图，可以从菜单再打开。
