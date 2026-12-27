## 简介

[Ollama](https://github.com/ollama/ollama) 运行大语言模型，并通过 HTTP API 提供服务。

模板使用 CPU 运行 Ollama，提供 50 GiB 存储空间，首次启动时没有预装模型。服务没有公网域名，也没有登录验证。能访问 API 的服务都能管理模型，请先检查项目的网络访问规则。

## 开始使用

1. 在 Zeabur 开源版打开 `ollama` 服务。**概览**显示副本已就绪，服务就启动好了。它没有域名。
2. 在同一项目中访问 `http://ollama:11434`。模板的 NetworkPolicy 放行同一命名空间内带有以下标签的客户端 Pod。其他网络策略也可以放行连接，例如允许项目内的所有服务互相访问。

   ```yaml
   templates.zeabur.com/ollama-client: "true"
   ```

3. 要从你的电脑使用 API，先转发端口，再用 `http://localhost:11434`。Zeabur 开源版没有转发端口的界面，请用 kubectl：

   ```sh
   kubectl -n <namespace> port-forward service/ollama 11434
   ```

4. 下载模型。请先看过模型的许可和大小。Pod 的内存上限是 8 GiB，所以放不下大模型。点击 `ollama` 服务页面顶部的**终端**，运行：

   ```sh
   ollama pull <模型>
   ```

这个服务没有密码，所以模板不会创建机密。

## 配置

### 连接 OpenAI 客户端

Ollama 有兼容 OpenAI 的 API。把客户端的 base URL 设成 `http://ollama:11434/v1`。客户端需要一个 API 密钥的值，但 Ollama 会忽略它，所以填任何文字都可以。详见 Ollama 文档的 [OpenAI compatibility](https://docs.ollama.com/api/openai-compatibility)。

### 列出和移除模型

点击 `ollama` 服务页面顶部的**终端**，运行：

```sh
ollama ls
ollama rm <模型>
```

详见 Ollama 文档的 [CLI reference](https://docs.ollama.com/cli)。

### 备份与恢复

- 卷 `ollama-data`（`/data`）：下载的模型和自建模型。能重新下载相同版本的可以跳过。

恢复后运行 `ollama ls`，核对备份前保存的模型列表。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### Pod 连接超时

请检查客户端 Pod 所在的命名空间和标签，确认地址为 `http://ollama:11434`。标签的写法见“开始使用”。

### 模型很慢或加载不了

这个模板用 CPU 运行，内存上限是 8 GiB，一次只加载一个模型。点击 `ollama` 服务页面顶部的**终端**，运行 `ollama ps` 查看加载了什么。模型放不下时，改选较小的模型。服务的**日志**标签页会显示原因。

```sh
ollama ps
```

详见 Ollama 文档的 [FAQ](https://docs.ollama.com/faq) 和 [Troubleshooting](https://docs.ollama.com/troubleshooting)。
