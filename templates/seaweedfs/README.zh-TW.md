## 簡介

[SeaweedFS](https://github.com/seaweedfs/seaweedfs) 是分散式的檔案與物件儲存。這個範本把它當成相容 S3 的物件儲存來跑，由 SeaweedFS Operator 管理：一個 master、一個 volume 伺服器、一個 filer 和一個 S3 閘道，各自跑在自己的 Pod 裡。儲存服務的名稱固定是 `files`。建立時，你可以選擇存放物件的磁碟區大小。

映像檔在範本裡以摘要值固定。目錄更新範本後，新建的儲存才會用上 SeaweedFS 新版。已經建立的儲存，只有在你換它的映像檔時才會更新。這時每個伺服器會一次一個 Pod 重新啟動，S3 會短暫停止。

S3 閘道從第一次啟動就要求金鑰。範本會產生一把管理員金鑰，它在所有儲存桶上什麼都能做。

## 開始使用

1. 在 Zeabur 開源版的專案裡打開這個物件儲存。顯示已就緒，就啟動好了。它沒有網域，也沒有網頁。
2. 同一個專案裡的應用程式連到以儲存名稱加上 `-s3` 命名的 Service，例如 `files-s3`，連接埠 `8333`，S3 端點填 `http://files-s3:8333`。請用路徑式請求，區域填什麼都可以，例如 `us-east-1`。
3. 取得管理員金鑰。它在機密 `seaweedfs-secrets` 裡：`access-key` 是存取金鑰 ID，`secret-key` 是私密存取金鑰。用 kubectl 讀取：

   ```sh
   kubectl -n <namespace> get secret seaweedfs-secrets -o jsonpath='{.data.access-key}' | base64 -d
   kubectl -n <namespace> get secret seaweedfs-secrets -o jsonpath='{.data.secret-key}' | base64 -d
   ```

4. 用這把金鑰建立儲存桶，例如在專案裡的 Pod 用 AWS CLI：

   ```sh
   aws --endpoint-url http://files-s3:8333 s3 mb s3://my-bucket
   ```

## 設定

### 替應用程式建立專用金鑰

管理員金鑰留給自己用，替每個應用程式各建一把只能用它自己儲存桶的金鑰。用 SeaweedFS Operator 的 `S3Identity`、`S3Credentials`、`S3Policy` 和 `S3PolicyBinding` 物件，或閘道的 IAM API，建立身分和政策。請參考 SeaweedFS wiki 的 [S3 Configuration](https://github.com/seaweedfs/seaweedfs/wiki/S3-Configuration)。

### 使用 AWS CLI 或 SDK

SeaweedFS 支援常見的 S3 呼叫。把端點設成 `-s3` 的 Service，並開啟路徑式定址。支援哪些呼叫，請參考 [AWS CLI with SeaweedFS](https://github.com/seaweedfs/seaweedfs/wiki/AWS-CLI-with-SeaweedFS) 和 [Amazon S3 API](https://github.com/seaweedfs/seaweedfs/wiki/Amazon-S3-API)。

### 備份與還原

- `files`：所有儲存貯體和存取政策。中繼資料在 filer，檔案內容在 volume server。
- Secret `seaweedfs-secrets`：管理員需要 `access-key` 和 `secret-key` 才能存取 S3 閘道。

1. 暫停 S3 用戶端寫入。
2. 用 `aws s3 sync` 或 `rclone` 把每個儲存貯體複製到別處。需要歷史版本時請另存。
3. 還原時先重建儲存貯體和政策，再複製回物件。

還原後比對儲存貯體內的物件名稱和檢查碼。

[範本資料的備份與還原步驟](https://oss.zeabur.com/zh-TW/docs/catalog/use-the-catalog/back-up-and-restore/)

## 疑難排解

### 寫入新的儲存桶失敗

SeaweedFS 把每個儲存桶寫進它自己的磁碟卷，每個 100 MB，範本讓每 GiB 儲存空間有十個磁碟卷。每個新的儲存桶一次佔 7 個，所以小的儲存只放得下幾個儲存桶。請加大儲存空間，或少用幾個儲存桶。請參考 SeaweedFS wiki 的 [Volume Management](https://github.com/seaweedfs/seaweedfs/wiki/Volume-Management)。

### S3 閘道沒有啟動
Operator 等 master、volume 和 filer 伺服器就緒後，才會啟動閘道。檢查 Seaweed 和它的 Pod。各伺服器需要什麼，請參考 [SeaweedFS Operator](https://github.com/seaweedfs/seaweedfs-operator)：

```sh
kubectl -n <namespace> get seaweed files
kubectl -n <namespace> get pods -l app.kubernetes.io/instance=files
```

### 請求失敗，回應 AccessDenied

每個請求都需要金鑰。檢查用戶端是否送出 `seaweedfs-secrets` 裡的存取金鑰和私密金鑰，或送出對這個儲存桶有權限的應用程式金鑰。請參考 SeaweedFS wiki 的 [S3 Credentials](https://github.com/seaweedfs/seaweedfs/wiki/S3-Credentials)。
