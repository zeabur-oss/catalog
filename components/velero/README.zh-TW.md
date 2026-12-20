## 簡介

Velero 把 Kubernetes 物件備份到 S3 相容儲存，也能還原。想備份、還原整個專案時就裝它。資料庫備份不需要它。

Velero 綁定 `cluster-admin`，能讀取並還原叢集裡所有的物件，所以只給管理員使用。沒有任何 Pod 是特權模式。CSI 快照是關閉的，也不執行節點代理程式，所以備份只有物件，不含磁碟區裡的檔案。資料請用資料庫 Operator 自己的備份。Velero 會把 Secret 原樣存進備份，所以安裝時會產生一把金鑰，讓 S3 伺服器加密每個備份物件（SSE-C）。

## 安裝前準備

先在叢集外準備一個 S3 儲存貯體，儲存服務要支援透過 HTTPS 使用 SSE-C。備份放在叢集裡的話，叢集一壞，備份也跟著沒了。安裝不需要任何設定：Velero 啟動時沒有備份存放位置。

## 使用方式

在 Zeabur 開源版打開**叢集** → **備份**，選一個 S3 目的地當作備份存放位置、設定排程、執行備份與還原。詳見[備份叢集並從備份還原](https://oss.zeabur.com/zh-TW/docs/zeabur/cluster/backups/)。

不用 Zeabur 的話，把儲存貯體的金鑰寫成 AWS 風格的憑證檔（在 `[default]` 設定檔裡）放進 Secret，再建立存放位置：

```sh
kubectl -n velero create secret generic backup-credentials --from-file=cloud=./credentials
kubectl apply -f - <<'YAML'
apiVersion: velero.io/v1
kind: BackupStorageLocation
metadata: {name: default, namespace: velero}
spec:
  provider: aws
  default: true
  objectStorage: {bucket: my-backups}
  credential: {name: backup-credentials, key: cloud}
  config:
    region: us-east-1
    s3Url: https://s3.example.com
    s3ForcePathStyle: "true"
    customerKeyEncryptionSecret: velero-backup-key/key
YAML
```

如果端點的憑證由你自己的 CA 簽發，在存放位置的 `spec.objectStorage` 加上 `caCert`，值是 base64 編碼的 CA。

產生的金鑰也存在它保護的備份裡。現在就複製到叢集外。沒有金鑰，就沒有人能讀取備份。

```sh
kubectl -n velero get secret velero-backup-key -o yaml > velero-backup-key.yaml
```

## 移除

移除 Velero 會刪除它的 Deployment。備份和還原會停止。CRD，以及 BackupStorageLocation、Backup、Schedule、Restore 物件會留在叢集裡。儲存貯體裡的備份和產生的金鑰也都會留著。請保管好金鑰，讀取舊備份時要用。移除前先讓執行中的備份跑完。詳見[移除元件](https://oss.zeabur.com/zh-TW/docs/zeabur/cluster/components/#移除元件)。

### 完整移除 Velero

重新安裝 Velero 時，如果 Helm 回報 Velero CRD 的欄位衝突，例如 `conflict with "velero-cli": .spec.versions`，就要這樣做。如果移除前 Velero 的伺服器版本比 chart 新，伺服器會寫入自己較新的 CRD，移除後這些 CRD 還在，就會發生這種衝突。

刪除 CRD 會刪除叢集裡所有 Velero 物件，例如 Backup、Schedule、Restore 和 BackupStorageLocation。儲存貯體裡的備份會留著。

先移除 Velero，再刪除它的 CRD：

```sh
kubectl delete crd -l component=velero
```

重新安裝 Velero，並把存放位置設回同一個儲存貯體。Velero 會依儲存貯體裡的備份重新建立 Backup 物件。排程要重新建立。

## 疑難排解

### 沒有存放位置，備份失敗

設定存放位置之前，`kubectl -n velero get backupstoragelocations` 什麼都不會列出。在備份頁面選一個目的地，或照上面的方式建立一個。

### 備份存放位置連不上

用 `kubectl -n velero get backupstoragelocations` 和 `kubectl -n velero describe backupstoragelocation default` 看它的狀態和訊息。再檢查儲存貯體、端點、區域和金鑰。Velero 的日誌用 `kubectl -n velero logs deploy/velero` 查看。

### 備份結果是 PartiallyFailed

設定 `defaultVolumesToFsBackup` 的備份會要求複製磁碟區檔案，但沒有節點代理程式，Velero 複製不了，所以部分失敗。執行 `kubectl -n velero get backups`，再用 `velero backup describe <backup> --details` 查看失敗的項目。把那個備份或排程的 `defaultVolumesToFsBackup` 關掉。
