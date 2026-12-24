## 簡介

[Keycloak](https://www.keycloak.org/) 是登入伺服器。應用程式把使用者帶到 Keycloak 登入，帳號、密碼、一次性驗證碼和登入狀態都由它管理。支援 OpenID Connect、OAuth 2.0 和 SAML。

這個範本在你的網域以正式環境模式執行一台 Keycloak，資料存在 PostgreSQL。安裝完成時管理員帳號已經建好。使用者不多時，Keycloak 大約使用 700 MiB 記憶體。

## 開始使用

1. 在 Zeabur 開源版打開 `keycloak` 服務。**概覽**顯示副本已就緒，伺服器就啟動好了。第一次啟動要準備伺服器和資料庫，需要一到兩分鐘。網域在**網路**分頁的**公開網域**，例如 `auth.example.com`。
2. 取得管理員密碼。打開**變數**，按 `KC_BOOTSTRAP_ADMIN_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `keycloak-secrets` 的 `admin-password`：

   ```sh
   kubectl -n <namespace> get secret keycloak-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```
3. 打開網域，用 `admin` 和這個密碼登入。
4. 替你的使用者建立一個 realm，也就是一組獨立的帳號和設定。按 **Manage realms**，再按 **Create realm**，名稱填 `myapp`，按 **Create**。原有的 `master` 只給 Keycloak 的管理員使用。
5. 新增使用者。按 **Users**，再按 **Create new user**，填使用者名稱後按 **Create**。到 **Credentials** 分頁按 **Set password** 設定密碼，對方第一次登入時會換成自己的密碼。
6. 登記你的應用程式。按 **Clients**，再按 **Create client**，**Client ID** 填 `web`，按 **Next**。開啟 **Client authentication**，按 **Next**，在 **Valid redirect URIs** 填應用程式的網址，例如 `https://www.example.com/*`，最後按 **Save**。**Client Secret** 在 **Credentials** 分頁。
7. 把這些值填進應用程式。變數名稱依應用程式或函式庫而定：

   ```dotenv
   OIDC_ISSUER=https://auth.example.com/realms/myapp
   OIDC_CLIENT_ID=web
   OIDC_CLIENT_SECRET=<Client Secret>
   ```

還沒有應用程式時，可以打開 `https://auth.example.com/realms/myapp/account`，用剛才的使用者試著登入。

## 設定

### 換掉臨時管理員

`admin` 只適合第一次設定時使用，所以 Keycloak 會在頁面上方顯示警告。請建立自己的管理員：

1. 按 **Manage realms**，選 `master`。按 **Users**，再按 **Add user** 建立帳號，並在 **Credentials** 分頁設定密碼。
2. 到 **Role mapping** 分頁，按 **Assign role** → **Realm roles**，勾選 `admin`，按 **Assign**。
3. 登出，改用新帳號登入，再刪除使用者 `admin`。

`keycloak-secrets` 裡的值只用來建立第一個帳號，重新啟動後 `admin` 不會再出現。

### 寄送 Email

重設密碼和驗證 Email 都需要郵件伺服器。在你的 realm 打開 **Realm settings** → **Email** 填寫。詳見 Keycloak 文件的 [Configuring email for a realm](https://www.keycloak.org/docs/latest/server_admin/#_email)。

### 修改伺服器選項

在**變數**分頁新增變數就能修改選項，例如 `KC_LOG_LEVEL`。修改 `KC_FEATURES` 這類建置選項時，Keycloak 下次啟動會重新準備，多花大約 20 秒。詳見 Keycloak 文件的 [All configuration](https://www.keycloak.org/server/all-config)。

### 備份資料

realm、使用者和設定都在 `keycloak-db` 資料庫。在專案裡打開 `keycloak-db`，在**備份**設定 S3 備份。想下載成檔案，按**更多** → **匯出**。詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `keycloak` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。過了幾分鐘還沒有就緒時，打開**部署紀錄**，切到**事件**。事件出現 `OOMKilled` 時，到**設定** → **運算資源**調高**記憶體上限**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

不用 Zeabur 開源版時，用 `kubectl -n <namespace> logs deployment/keycloak` 看日誌，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 看事件。

### Keycloak 顯示「Invalid parameter: redirect_uri」

應用程式送出的網址不在 client 的 **Valid redirect URIs** 裡。從網址列複製 `redirect_uri` 的值，加進去就可以。

### 應用程式因為 issuer 不符而拒絕權杖

issuer 一律是 `https://<你的網域>/realms/<realm>`，同一個專案裡的應用程式也一樣，不要填 `http://keycloak:8080`。改過服務的網域後，請把變數 `DOMAIN` 改成新的網域。
