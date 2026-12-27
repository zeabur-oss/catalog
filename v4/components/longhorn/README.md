## Introduction

Longhorn is block storage that keeps copies of each volume on other nodes. A volume survives the loss of its node, follows its Pod to another node, and can grow in place. On a single node a copy has no other node to go to, but you still get expandable volumes and snapshots. It does not run on KubeSolo.

The component installs two storage classes, `longhorn` and `longhorn-local`. Neither is the default class: `local-path` stays the default on K3s. Set `persistence.defaultClass` to make `longhorn` the default, for example on RKE2, which has no `local-path`.

Longhorn runs privileged Pods on every node. They mount `/dev`, `/proc`, `/boot`, `/etc` and `/var/lib/longhorn` from the host, and they manage Pods, PersistentVolumes and storage classes in the whole cluster. The Longhorn UI has no login. It has no Ingress, and a NetworkPolicy blocks other Pods from reaching it.

## Before you install

Prepare every node first:

- open-iscsi, with `iscsid` running and the `iscsi_tcp` module loaded.
- An NFSv4 client, for ReadWriteMany volumes and NFS backups.
- `bash`, `curl`, `findmnt`, `grep`, `awk`, `blkid` and `lsblk`.
- If `multipathd` runs, a blacklist entry for Longhorn's disks. See [the Longhorn multipath guide](https://longhorn.io/kb/troubleshooting-volume-with-multipath/).

Run `longhornctl check preflight` on a node to check it. After the install, `kubectl -n longhorn-system get nodes.longhorn.io` shows the same result in each node's conditions.

## Use it

In Zeabur OSS, pick **Replicated disk** under **Storage class** when you add a volume. See [Choose a storage class](https://oss.zeabur.com/docs/zeabur/configure/volumes/#choose-a-storage-class). Outside Zeabur OSS, set `storageClassName: longhorn` on the PVC:

```yaml
apiVersion: v1
kind: PersistentVolumeClaim
metadata: {name: data, namespace: <namespace>}
spec:
  accessModes: [ReadWriteOnce]
  storageClassName: longhorn
  resources:
    requests: {storage: 1Gi}
```

To open the Longhorn UI, run `kubectl -n longhorn-system port-forward svc/longhorn-frontend 8080:80`, then browse to `http://localhost:8080`. See the [Longhorn documentation](https://longhorn.io/docs/1.13.0/).

### Choose `longhorn` or `longhorn-local`

- `longhorn` keeps `defaultSettings.defaultReplicaCount` copies of each volume, each on another node. Pick it for data that must survive the loss of a node and that has no copy elsewhere, such as a database with one instance.
- `longhorn-local` keeps one copy, on the node that runs the Pod (`dataLocality: strict-local`). Writes do not cross the network, so there is no traffic between nodes for them. Pick it for data that is cheap to lose or that copies itself: metrics, logs, a build cache, or a database with two or more instances. VictoriaMetrics and Zeabur Builder have a setting for it.

The trade-off: a `longhorn-local` volume lives on one node's disk. While that node is down, the Pod cannot start on another node and waits for it. If the disk is lost, the data is lost. Unlike `local-path`, a `longhorn-local` volume still has a size limit, can grow, and has snapshots.

A claim's class cannot change. To move data to the other class, create a new claim and copy the data.

### How many copies

`defaultSettings.defaultReplicaCount` is the number of copies of a new `longhorn` volume. It is `1`. Set it to 2 on a cluster with two nodes and to 3 on a cluster with three or more. Change it when nodes join or leave. A new value applies only to volumes created after the change: each volume keeps its own count. To change an existing volume, open it in the Longhorn UI and update its replica count. With fewer nodes than copies, volumes still attach and gain the missing copies as nodes join.

## Remove it

Removing Longhorn deletes its volumes and their data. Back up first, and move every workload off Longhorn volumes. Longhorn refuses to uninstall until you confirm it:

```sh
kubectl -n longhorn-system patch -p '{"value": "true"}' --type=merge lhs deleting-confirmation-flag
```

The `longhorn-static` storage class stays, because Longhorn creates it without an owner. Delete it by hand. See [Remove components](https://oss.zeabur.com/docs/zeabur/cluster/components/#remove-components).

## Troubleshooting

### A node is not Ready

Run `kubectl -n longhorn-system get nodes.longhorn.io`. The node's Ready condition names what the node lacks, such as open-iscsi, an NFS client or a kernel module. Install it on that node.

### A volume stays degraded or won't attach

Check the Pods with `kubectl -n longhorn-system get pods`. Then read `kubectl -n longhorn-system get volumes.longhorn.io`. A cluster with fewer nodes than copies runs the volume with fewer copies until more nodes join.
