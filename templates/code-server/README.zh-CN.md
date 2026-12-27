## 简介

[code-server](https://github.com/coder/code-server) 在远程服务器上运行 Visual Studio Code，让你直接通过浏览器编写代码、从 Open VSX 安装扩展，以及使用集成终端。

这个模板在 HTTPS 与密码保护后运行单个 `code-server` 实例，并将 `/home/coder`（包含 `/home/coder/workspace` 工作区目录、编辑器配置与已安装的扩展）持久保存在 `10Gi` 的 PersistentVolumeClaim 上。

## 开始使用

1. 在 Zeabur 开源版打开 `code-server` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**，也就是你在安装表单填的域名。
2. 从机密变量 `code-server-secrets` 的 `password` 读取自动生成的登录密码。打开**变量**，点击 `PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `code-server-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret code-server-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 在浏览器打开 `https://<你的域名>/`，粘贴密码登录，即可在 `/home/coder/workspace` 开始开发。

## 配置

### 在无 sudo 与 apt 的环境下安装开发工具

这个模板按 Restricted Pod Security Standard 运行，且根文件系统只读，因此已禁用 `sudo` 与 `apt`。镜像已内置 `git`、`git-lfs`、`curl`、`wget`、`ssh`、`zsh`、`vim` 与 `nano`。如需安装编程语言运行时或 CLI 工具（例如 `uv`、`rustup`、`fnm` 或 `mise`），请安装到 `/home/coder` 下（如 `~/.local/bin`），无需 root 权限即可在重启后持久保留。

### 预览本地开发服务

在集成终端启动开发服务器（例如监听 `3000` 端口）后，可在浏览器访问 `https://<你的域名>/proxy/3000/`，通过已认证的 `code-server` 会话直接预览。详见 [Accessing web services](https://coder.com/docs/code-server/guide#accessing-web-services)。

### 更换登录密码

修改机密变量 `code-server-secrets` 中的 `password` 后，请重启 `code-server` 服务，使 Pod 重新加载新的环境变量。

### 备份与恢复

- 卷 `code-server-data`（`/home/coder`）：项目文件、编辑器配置和扩展。
- Secret `code-server-secrets`：没有 `password` 就无法登录编辑器。

先保存正在编辑的文件，再停服务。

恢复后打开一个旧项目，看看文件和扩展是否齐全。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `code-server` 服务，确认**概览**显示副本已就绪，再看**日志**选项卡。副本一直重启时，打开**部署记录**，切换到**事件**。如果事件显示 `OOMKilled`（运行较重的语言服务器时常见），到**设置** → **计算资源**调高**内存上限**。详见[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

域名或证书一直处于等待中时，看[添加公开域名与 HTTPS](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)的“遇到问题”。

### 执行 sudo 或 apt-get 报错 Operation not permitted 或 Read-only file system

容器已关闭提权（`allowPrivilegeEscalation: false`），且根目录 `/` 为只读挂载。请将用户态软件包与语言版本管理器安装到 `/home/coder` 目录下，不要修改系统目录。
