## 簡介

[Verdaccio](https://verdaccio.org/) 是私有的 npm registry。你把自己的套件發布上去，再用 npm、pnpm、Yarn 或 Bun 安裝。它也會轉送 npmjs.org 的套件並保留一份，所以只要設定一個 registry 網址。

這個範本在你的網域後面執行一個 Verdaccio，套件存在磁碟區。使用者 `admin` 已經建立好，外人不能註冊，瀏覽和安裝套件都要先登入。

## 開始使用

1. 在 Zeabur 開源版打開 `verdaccio` 服務。**概覽**顯示副本已就緒，registry 就可以使用了。網域在**網路**分頁的**公開網域**，例如 `npm.example.com`。
2. 取得 `admin` 的密碼。打開**變數**分頁，按 `ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `verdaccio-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret verdaccio-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. 在自己的電腦登入。使用者名稱填 `admin`，再填密碼：

   ```sh
   npm login --registry https://npm.example.com
   ```

4. 發布套件。在 `package.json` 填好名稱，例如 `@yourcompany/hello`，再到套件的資料夾執行：

   ```sh
   npm publish --registry https://npm.example.com
   ```

5. 在專案裡安裝。先把這一行寫進專案的 `.npmrc`，npm 就會固定使用你的 registry：

   ```ini
   registry=https://npm.example.com/
   ```

   ```sh
   npm install @yourcompany/hello
   ```

用瀏覽器打開網域，以 `admin` 登入，就能看到你的套件。同一個專案裡的應用程式和建置工作也可以用 `http://verdaccio:4873`。

## 設定

### 在 CI 使用

`npm login` 會把權杖寫進你電腦的 `~/.npmrc`，就是結尾是 `_authToken=...` 的那一行。把權杖存成 CI 的機密變數，例如 `NPM_TOKEN`，再把這幾行寫進專案的 `.npmrc`：

```ini
registry=https://npm.example.com/
//npm.example.com/:_authToken=${NPM_TOKEN}
```

### 新增使用者

打開 `verdaccio` 服務的**終端機**，換成新的名稱和密碼後執行：

```sh
node -e 'const [name, password] = process.argv.slice(1);
require("fs").appendFileSync("/verdaccio/storage/htpasswd", name + ":" +
  require("/usr/local/lib/node_modules/verdaccio/node_modules/bcryptjs").hashSync(password, 10) + "\n")' \
  alice 'her-password'
```

新的使用者馬上就能登入。

### 更換 admin 的密碼

修改機密變數 `verdaccio-secrets` 的 `password`，再重新啟動服務。用舊密碼取得的權杖會失效。

### 讓 scope 只留在內部

Verdaccio 預設也會向 npmjs.org 查詢跟你同名的套件。要讓自己的 scope 不再查詢，到專案的**物件**頁面打開 ConfigMap `verdaccio-config`，切到 YAML 後按**編輯**，把這段加在 `packages` 的最前面，檢查並套用，再重新啟動 `verdaccio` 服務：

```yaml
      '@yourcompany/*':
        access: $authenticated
        publish: $authenticated
        unpublish: $authenticated
```

詳見 [Protecting packages](https://verdaccio.org/docs/packages)。

### 開放所有人安裝

在同一個 ConfigMap 把 `access: $authenticated` 改成 `access: $all`。發布套件還是要先登入。

### 備份與還原

- 磁碟區 `verdaccio-storage`（`/verdaccio/storage`）：`data` 裡的套件和 `htpasswd` 裡的帳號。
- Secret `verdaccio-secrets`：換掉 `password` 會讓用舊管理員密碼產生的權杖失效。

先暫停發布套件。

還原後先不連上游，下載原有的私有套件版本並比對檢查碼。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### npm 顯示 E401 或 authorization required

你還沒有登入這個 registry。用 `--registry` 加上你的網域，重新執行 `npm login`。在 CI 裡，確認有設定 `NPM_TOKEN`，而且 `.npmrc` 裡的網址是你的網域。

### npm publish 顯示 You cannot publish over the previously published versions

registry 裡已經有這個版本。把 `package.json` 的 `version` 改成更高的版本，再發布一次。

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `verdaccio` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。副本沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled`，表示服務的記憶體不夠，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

詳見 Zeabur 開源版文件的[調整副本、資源與健康檢查](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/service-settings/)和[查看日誌、事件與用量，開啟終端機](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/logs-terminal/)。
