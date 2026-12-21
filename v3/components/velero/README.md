## Introduction

Velero backs up Kubernetes objects to S3-compatible storage, and restores them. Install it when you want to back up and restore whole projects. Database backups don't need it.

Velero is bound to `cluster-admin`. It reads and restores every object in the cluster, so only administrators should use it. No Pod is privileged. CSI snapshots are off, and no node agent runs, so backups hold objects but not the files in volumes. Use the database operators' own backups for data. Velero stores Secrets in a backup as they are, so the install generates a key that the S3 server uses to encrypt every backup object (SSE-C).

## Before you install

Prepare an S3 bucket outside this cluster, on storage that supports SSE-C over HTTPS. If you store backups in the cluster, losing the cluster also loses the backups. The install needs no settings: Velero starts with no backup location.

## Use it

In Zeabur OSS, open **Cluster** → **Backups** to pick an S3 destination as the backup location, set the schedule, run a backup, and restore. See [Back up a cluster and restore from a backup](https://oss.zeabur.com/docs/zeabur/cluster/backups/).

Without Zeabur, put the bucket's keys in a Secret as an AWS-style credentials file with a `[default]` profile, then create the location:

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

If the endpoint's certificate comes from your own CA, add `caCert` to the location's `spec.objectStorage` with the CA in base64.

The generated key is also inside the backups it protects. Copy it out of the cluster now. Without it, no one can read your backups.

```sh
kubectl -n velero get secret velero-backup-key -o yaml > velero-backup-key.yaml
```

## Remove it

Removing Velero deletes its Deployment. Backups and restores stop. The CRDs, and the BackupStorageLocation, Backup, Schedule and Restore objects, stay in the cluster. The backups in your bucket and the generated key stay too. Keep the key: you need it to read old backups. Before you remove Velero, let running backups finish. See [Remove components](https://oss.zeabur.com/docs/zeabur/cluster/components/#remove-components).

### Remove Velero completely

Do this when installing Velero again fails because Helm reports a field conflict on a Velero CRD, such as `conflict with "velero-cli": .spec.versions`. The conflict happens when the Velero you removed ran a newer server than its chart: that server wrote its own, newer CRDs, and they stayed after the removal.

Deleting the CRDs deletes every Velero object in the cluster, such as the Backup, Schedule, Restore and BackupStorageLocation objects. The backups in your bucket stay.

Remove Velero, then delete its CRDs:

```sh
kubectl delete crd -l component=velero
```

Install Velero again and set the backup location to the same bucket. Velero then makes the Backup objects again from the backups in the bucket. Recreate the schedules.

## Troubleshooting

### A backup fails because there is no location

`kubectl -n velero get backupstoragelocations` lists nothing until a location is set. Pick a destination on the Backups page, or create one as shown above.

### The backup location is not reachable

Check the location's phase and message with `kubectl -n velero get backupstoragelocations` and `kubectl -n velero describe backupstoragelocation default`. Then check the bucket, endpoint, region and keys. Read Velero's logs with `kubectl -n velero logs deploy/velero`.

### A backup ends as PartiallyFailed

A backup that sets `defaultVolumesToFsBackup` asks for volume files, which Velero can't copy without a node agent, so it fails in part. Run `kubectl -n velero get backups`, then `velero backup describe <backup> --details` to see the failed items. Turn `defaultVolumesToFsBackup` off for that backup or schedule.
