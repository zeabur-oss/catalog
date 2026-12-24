## 简介

[Gotenberg](https://gotenberg.dev/) 是生成 PDF 的 API。应用把 HTML、网页地址，或 Word、Excel、PowerPoint 文件发过去，就会得到 PDF。常用来制作发票、报表和文档预览。

这个模板运行一个 Gotenberg，内含 Chromium 和 LibreOffice。它没有网页，由同一个项目的服务调用，每个请求都要带密码。

## 开始使用

1. 在 Zeabur 开源版打开 `gotenberg` 服务。**概览**显示副本已就绪，API 就可以使用了。
2. 获取密码。打开**变量**标签页，点击 `GOTENBERG_API_BASIC_AUTH_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `gotenberg-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret gotenberg-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 把地址、用户名和密码交给同一个项目的应用。变量名称由应用决定，例如：

   ```sh
   GOTENBERG_URL=http://gotenberg:3000
   GOTENBERG_USERNAME=gotenberg
   GOTENBERG_PASSWORD=<密码>
   ```

4. 在项目里找一个有 `curl` 的服务，从它的终端测试。这个命令把网页转成 `page.pdf`：

   ```sh
   curl -u 'gotenberg:<密码>' http://gotenberg:3000/forms/chromium/convert/url \
     --form url=https://example.com -o page.pdf
   ```

   转换 HTML 时，文件名必须是 `index.html`。Office 文档用另一个路径：

   ```sh
   curl -u 'gotenberg:<密码>' http://gotenberg:3000/forms/chromium/convert/html \
     --form files=@index.html -o page.pdf
   curl -u 'gotenberg:<密码>' http://gotenberg:3000/forms/libreoffice/convert \
     --form files=@report.docx -o report.pdf
   ```

纸张大小、边距和页眉等选项，见 [Convert with Chromium](https://gotenberg.dev/docs/convert-with-chromium/convert-html-to-pdf) 和 [Convert with LibreOffice](https://gotenberg.dev/docs/convert-with-libreoffice/convert-to-pdf)。

## 配置

### 转换陌生人的内容

别人可以把自己的 HTML、链接或文档发进你的应用时，到 `gotenberg` 服务的**变量**标签页添加这些变量，再重启。Gotenberg 就会拒绝访问私有地址，例如你的其他服务：

```sh
CHROMIUM_DENY_PRIVATE_IPS=true
LIBREOFFICE_DENY_PRIVATE_IPS=true
API_DOWNLOAD_FROM_DENY_PRIVATE_IPS=true
WEBHOOK_DENY_PRIVATE_IPS=true
```

开启后，应用不能再把同一个项目里的网页地址交给 Gotenberg，要改发 HTML。详见 [Configuration](https://gotenberg.dev/docs/configuration)。

### 转换大型文档

请求超过 30 秒就会中止。需要更久时，设置变量 `API_TIMEOUT`，例如 `120s`，再重启服务。

## 故障排除

### 请求返回 401

用户名或密码没有填，或填错了。用户名是 `gotenberg`。

### 转换失败或服务重启

先看 `gotenberg` 服务的**日志**标签页。**部署记录**的**事件**出现 `OOMKilled`，表示这份文档需要更多内存。到**设置** → **计算资源**调高**内存上限**，或减少同时转换的文档。
