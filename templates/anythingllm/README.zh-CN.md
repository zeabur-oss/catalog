## 简介

[AnythingLLM](https://anythingllm.com/) 是和你的文档对话、运行 AI 智能体的应用。模型服务商和向量数据库由你选。不做任何改动时，向量存在内置的 LanceDB。

这个模板在你的域名后面运行一个 AnythingLLM。数据包含 SQLite、LanceDB 和你上传的文件，都放在 10 GiB 的卷上。网页界面从第一次启动起就要输入自动生成的密码。

## 开始使用

1. 在 Zeabur 开源版打开 `anythingllm` 服务。**概览**显示副本已就绪，服务就启动好了。域名在**网络**标签页的**公开域名**中，就是你在安装表单填的域名，例如 `anythingllm.example.com`。
2. 获取密码。在 `anythingllm` 服务打开**变量**，点击 `AUTH_TOKEN` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `anythingllm-secrets` 的 `auth-token`：

   ```sh
   kubectl -n <namespace> get secret anythingllm-secrets -o jsonpath='{.data.auth-token}' | base64 -d
   ```

3. 打开域名，用这个密码登录，再到 AnythingLLM 的设置里选择模型服务商。

## 配置

### 修改密码

AnythingLLM 每次启动都会从机密变量读取密码。要修改的话，编辑 `anythingllm-secrets` 里的 `auth-token`，再点击 `anythingllm` 服务页面上方的**重启**。在 AnythingLLM 开启多用户模式后，就改用账号登录，不再用这个密码。

### 保管加密密钥

AnythingLLM 用 `anythingllm-secrets` 里的 `sig-key` 和 `sig-salt`，加密它保存的密钥和设置。请自己留一份备份。机密丢了的话，AnythingLLM 就读不回这些内容，要重新输入。

### 备份与恢复

- 卷 `anythingllm-data`（`/app/server/storage`）：包含 SQLite、LanceDB、上传文件和网页设置 `.env`。
- Secret `anythingllm-secrets`：解密已保存的设置和 API 密钥需要 `sig-key` 和 `sig-salt`。

完整备份时请先停止 `anythingllm`，运行中复制的 SQLite 数据可能与索引不一致。

需要单独保存 `/app/server/storage` 时，在 `anythingllm` 运行期间打开**文件**标签页下载。大文件夹可以用 kubectl 复制。

```sh
kubectl -n <namespace> get pods
kubectl -n <namespace> cp <replica>:/app/server/storage ./anythingllm-data
```

恢复后进入已有工作区，查看模型服务商的配置。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `anythingllm` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。

### 服务启动要等一下

AnythingLLM 每次启动都会先准备数据库，之后网页界面才会响应。请等到**概览**显示副本已就绪。
