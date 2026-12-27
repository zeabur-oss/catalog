## 簡介

[HedgeDoc](https://hedgedoc.org/) 是在瀏覽器裡寫 Markdown 筆記的編輯器。多個人可以同時寫同一份筆記，寫完用一個連結就能分享成網頁。

這個範本在你的網域執行 HedgeDoc，筆記存在 PostgreSQL，上傳的圖片放在磁碟區。安裝完成時你的帳號已經建好，訪客不能自行註冊。

## 開始使用

1. 在 Zeabur 開源版打開 `hedgedoc` 服務。**概覽**顯示副本已就緒，網站就啟動好了。網域在**網路**分頁的**公開網域**，例如 `docs.example.com`。
2. 取得你的密碼。打開**變數**，按 `FIRST_USER_PASSWORD` 旁的眼睛圖示。不用 Zeabur 開源版時，用 kubectl 讀取機密變數 `hedgedoc-secrets` 的 `password`：

   ```sh
   kubectl -n <namespace> get secret hedgedoc-secrets -o jsonpath='{.data.password}' | base64 -d
   ```
3. 打開網域，按**登入**，輸入安裝時填的 Email 和這個密碼。
4. 按**建立筆記**，在左半邊開始寫，例如：

   ```markdown
   # 團隊手冊

   歡迎加入。
   ```

   右半邊會顯示結果。內容會邊寫邊存。
5. 按上方的**發表**。打開的頁面就是分享用的網頁，網址可以傳給任何人。

新筆記只要有連結就能閱讀，有帳號的人都能編輯。想調整的話，按筆記右上角的 **EDITABLE**，選擇誰能閱讀和編輯。

## 設定

### 新增成員

打開 `hedgedoc` 服務，按頁面上方的**終端機**，執行下面的指令，Email 換成對方的：

```sh
bin/manage_users --add alice@example.com
```

出現提示時輸入一組密碼，再自己傳給對方，因為 HedgeDoc 不會寄信。對方馬上就能登入。不用 Zeabur 開源版時，在指令前面加上 `kubectl -n <namespace> exec -it deployment/hedgedoc --`。

### 修改密碼

HedgeDoc 沒有修改密碼的頁面。請在**終端機**執行這個指令，再輸入新密碼：

```sh
bin/manage_users --reset you@example.com
```

`hedgedoc-secrets` 裡的值只用來建立第一個帳號，重新啟動後不會變回舊密碼。要移除帳號，用 `bin/manage_users --del`。

### 用 GitHub、Google 或公司帳號登入

HedgeDoc 也支援 GitHub、GitLab、Google、LDAP、SAML 和 OAuth 2.0 登入。在**變數**分頁加上對應的變數就能使用。詳見 HedgeDoc 文件的 [Configuration](https://docs.hedgedoc.org/configuration/)。

### 備份資料

筆記和帳號都在 `hedgedoc-db` 資料庫。在專案裡打開 `hedgedoc-db`，在**備份**設定 S3 備份。想下載成檔案，按**更多** → **匯出**。上傳的圖片在磁碟區 `hedgedoc-uploads`，資料庫備份不包含這些圖片。詳見 Zeabur 開源版文件的[設定 S3 備份](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#設定-s3-備份)和[下載資料庫傾印檔](https://oss.zeabur.com/zh-TW/docs/zeabur/deploy/databases/#下載資料庫傾印檔)。

## 疑難排解

### 頁面顯示 502 或打不開

在 Zeabur 開源版打開 `hedgedoc` 服務。確認**概覽**顯示副本已就緒，再看**日誌**分頁。第一次啟動要等資料庫，大約一分鐘。副本沒有就緒時，打開**部署紀錄**，切到**事件**。網域或憑證一直沒有完成時，見網域文件的[遇到問題](https://oss.zeabur.com/zh-TW/docs/zeabur/configure/domains/#遇到問題)。

不用 Zeabur 開源版時，用 `kubectl -n <namespace> logs deployment/hedgedoc` 看日誌，用 `kubectl -n <namespace> get events --sort-by=.lastTimestamp` 看事件。

### 登入時出現「Invalid email or password」

第一個帳號的 Email 是安裝時填的那一個。改過密碼之後，`hedgedoc-secrets` 裡的密碼就不能用了，請照上面的方法用 `bin/manage_users --reset` 重設。

### 頁面跑版，或編輯器連不上

HedgeDoc 用變數 `CMD_DOMAIN` 產生連結，只能在那個網域使用。改過服務的網域後，請到**變數**分頁把 `CMD_DOMAIN` 改成新的網域。
