## Introduction

Local Path Provisioner creates a volume as a directory on the disk of one node. The StorageClass `local-path` binds a claim when the first pod that uses it is scheduled, so the volume sits on that pod's node.

It adds almost no CPU, memory or disk load, which suits small clusters and single-replica workloads such as one database. k3s and KubeSolo already ship a StorageClass with this name; install this component on RKE2, or on k3s started with `--disable=local-storage`.

## Before you install

- **One node only.** A volume lives on one node. The pod that uses it always runs there, and if the node is lost, the data is lost with it.
- **No replication and no snapshots.** Back up the data yourself, for example with a database's own backup or with Velero or K8up.
- **The size is not enforced.** A claim's requested size is not a quota; a volume can fill the disk of its node.

## Use it

Three settings control the class:

- `nodePathMap`: the directory on each node that holds the volumes. The default, `/var/lib/rancher/k3s/storage`, is the path k3s uses. Set `/var/lib/rancher/rke2/storage` on RKE2, or a path on a larger disk.
- `storageClass.defaultClass`: set `true` to make `local-path` the default StorageClass, so claims without a class use it. Leave it `false` where a default class already exists.
- `storageClass.reclaimPolicy`: `Delete` (the default) removes a volume's directory when its claim is deleted. Set `Retain` to keep the data on the node until you remove it yourself.

Check that the class exists:

```sh
kubectl get storageclass local-path
```

## Remove it

Removing the component deletes the StorageClass and the provisioner. Existing volumes and their data stay on the nodes, but a claim you delete afterward leaves its volume and directory behind, because nothing is left to clean up.

## Troubleshooting

### A claim stays Pending

The class waits for a pod to use the claim. Check that a pod mounts it (`kubectl describe pvc <name>`), then check the provisioner: `kubectl -n local-path-provisioner get pods` and `kubectl -n local-path-provisioner logs deploy/local-path-provisioner`.
