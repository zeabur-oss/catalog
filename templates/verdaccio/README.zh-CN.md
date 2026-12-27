## 简介

[Verdaccio](https://verdaccio.org/) 是私有的 npm registry。你把自己的包发布上去，再用 npm、pnpm、Yarn 或 Bun 安装。它也会转发 npmjs.org 的包并保留一份，所以只要设置一个 registry 地址。

这个模板在你的域名后面运行一个 Verdaccio，包存在卷上。用户 `admin` 已经创建好，外人不能注册，浏览和安装包都要先登录。

## 开始使用

1. 在 Zeabur 开源版打开 `verdaccio` 服务。**概览**显示副本已就绪，registry 就可以使用了。域名在**网络**标签页的**公开域名**中，例如 `npm.example.com`。
2. 获取 `admin` 的密码。打开**变量**标签页，点击 `ADMIN_PASSWORD` 旁的眼睛图标。不用 Zeabur 开源版时，用 kubectl 读取机密变量 `verdaccio-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret verdaccio-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 在自己的电脑登录。用户名填 `admin`，再填密码：

   ```sh
   npm login --registry https://npm.example.com
   ```

4. 发布包。在 `package.json` 填好名称，例如 `@yourcompany/hello`，再到包的文件夹执行：

   ```sh
   npm publish --registry https://npm.example.com
   ```

5. 在项目里安装。先把这一行写进项目的 `.npmrc`，npm 就会固定使用你的 registry：

   ```ini
   registry=https://npm.example.com/
   ```

   ```sh
   npm install @yourcompany/hello
   ```

用浏览器打开域名，以 `admin` 登录，就能看到你的包。同一个项目里的应用和构建任务也可以用 `http://verdaccio:4873`。

## 配置

### 在 CI 使用

`npm login` 会把令牌写进你电脑的 `~/.npmrc`，就是结尾是 `_authToken=...` 的那一行。把令牌存成 CI 的机密变量，例如 `NPM_TOKEN`，再把这几行写进项目的 `.npmrc`：

```ini
registry=https://npm.example.com/
//npm.example.com/:_authToken=${NPM_TOKEN}
```

### 新增用户

打开 `verdaccio` 服务的**终端**，换成新的名称和密码后执行：

```sh
node -e 'const [name, password] = process.argv.slice(1);
require("fs").appendFileSync("/verdaccio/storage/htpasswd", name + ":" +
  require("/usr/local/lib/node_modules/verdaccio/node_modules/bcryptjs").hashSync(password, 10) + "\n")' \
  alice 'her-password'
```

新用户马上就能登录。

### 更换 admin 的密码

修改机密变量 `verdaccio-secrets` 的 `password`，再重启服务。用旧密码获取的令牌会失效。

### 让 scope 只留在内部

Verdaccio 默认也会向 npmjs.org 查询跟你同名的包。要让自己的 scope 不再查询，到项目的**对象**页面打开 ConfigMap `verdaccio-config`，切换到 YAML 后点击**编辑**，把这段加在 `packages` 的最前面，检查并应用，再重启 `verdaccio` 服务：

```yaml
      '@yourcompany/*':
        access: $authenticated
        publish: $authenticated
        unpublish: $authenticated
```

详见 [Protecting packages](https://verdaccio.org/docs/packages)。

### 开放所有人安装

在同一个 ConfigMap 把 `access: $authenticated` 改成 `access: $all`。发布包还是要先登录。

### 备份与恢复

- 卷 `verdaccio-storage`（`/verdaccio/storage`）：`data` 下的软件包和 `htpasswd` 中的用户。
- Secret `verdaccio-secrets`：用旧管理员密码生成的令牌在更换 `password` 后会失效。

备份前暂停发布软件包。

恢复后断开上游，下载已有版本的私有包并核对校验和。

[模板数据的备份和还原步骤](https://oss.zeabur.com/zh-CN/docs/catalog/use-the-catalog/back-up-and-restore/)

## 故障排除

### npm 显示 E401 或 authorization required

你还没有登录这个 registry。用 `--registry` 加上你的域名，重新执行 `npm login`。在 CI 里，确认设置了 `NPM_TOKEN`，而且 `.npmrc` 里的地址是你的域名。

### npm publish 显示 You cannot publish over the previously published versions

registry 里已经有这个版本。把 `package.json` 的 `version` 改成更高的版本，再发布一次。

### 页面显示 502 或打不开

在 Zeabur 开源版打开 `verdaccio` 服务。确认**概览**显示副本已就绪，再看**日志**标签页。副本没有就绪时，打开**部署记录**，切换到**事件**。事件出现 `OOMKilled`，表示服务的内存不够，到**设置** → **计算资源**调高**内存上限**。域名或证书一直没有完成时，见域名文档的[遇到问题](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/domains/#遇到问题)。

详见 Zeabur 开源版文档的[调整副本、资源和健康检查](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/service-settings/)和[查看日志、事件和用量，打开终端](https://oss.zeabur.com/zh-CN/docs/zeabur/configure/logs-terminal/)。
