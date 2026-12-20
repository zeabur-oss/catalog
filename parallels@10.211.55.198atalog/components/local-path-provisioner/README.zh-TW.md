## 簡介

Local Path Provisioner 把每個磁碟區建成單一節點磁碟上的一個目錄。StorageClass `local-path` 會等第一個使用這個 claim 的 Pod 排程後才綁定，所以磁碟區就在那個 Pod 所在的節點上。

它幾乎不增加 CPU、記憶體或磁碟負擔，適合小型叢集和單一副本的工作負載，例如單一資料庫。k3s 和 KubeSolo 已內建同名的 StorageClass；RKE2，或用 `--disable=local-storage` 啟動的 k3s，才需要安裝這個元件。

## 安裝前準備

- **只在一個節點上。** 磁碟區存在一個節點上，使用它的 Pod 永遠在那裡執行。節點遺失時，資料也會一起遺失。
- **沒有複寫，也沒有快照。** 請自己備份資料，例如用資料庫本身的備份功能，或用 Velero、K8up。
- **容量不會強制限制。** claim 要求的大小不是配額，磁碟區可能把節點的磁碟用滿。

## 使用方式

三個設定控制這個 class：

- `nodePathMap`：每個節點上存放磁碟區的目錄。預設 `/var/lib/rancher/k3s/storage` 是 k3s 使用的路徑。RKE2 請設成 `/var/lib/rancher/rke2/storage`，或設成空間較大的磁碟上的路徑。
- `storageClass.defaultClass`：設成 `true` 會讓 `local-path` 成為預設 StorageClass，沒指定 class 的 claim 就會用它。叢集已有預設 class 時，保持 `false`。
- `storageClass.reclaimPolicy`：`Delete`（預設）會在 claim 刪除時移除磁碟區的目錄。設成 `Retain` 則把資料留在節點上，直到你自己移除。

檢查這個 class：

```sh
kubectl get storageclass local-path
```

## 移除

移除元件會刪除 StorageClass 和 provisioner。既有的磁碟區和資料會留在節點上，但之後刪除 claim 時，因為已沒有程式負責清理，它的磁碟區和目錄會留下來。

## 疑難排解

### claim 一直是 Pending

這個 class 會等 Pod 使用 claim。先確認有 Pod 掛載它（`kubectl describe pvc <name>`），再檢查 provisioner：`kubectl -n local-path-provisioner get pods`，並用 `kubectl -n local-path-provisioner logs deploy/local-path-provisioner` 看日誌。
