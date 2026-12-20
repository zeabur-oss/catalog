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

## Troubleshooting

### Reinstall fails with a conflict on spec.versions

Helm installs the CRDs bundled in the chart before the upgrade hook runs.
A previous installation can leave CRDs owned by `velero-cli`. If the chart
ships a different schema, Helm can fail before the hook can update it.
Keep the CRDs and the backup objects. Compare the chart with the server
version before retrying. Deleting a CRD removes its custom resources.

After rendering the catalog, run `bash scripts/ci/velero-crds.sh` to compare
the bundled version lists with the schemas embedded in the pinned CLI.
A difference flags a review, including changes to descriptions and printer
columns. It does not prove a conflict on a particular cluster.

### A backup fails because there is no location

`kubectl -n velero get backupstoragelocations` lists nothing until a location is set. Pick a destination on the Backups page, or create one as shown above.

### The backup location is not reachable

Check the location's phase and message with `kubectl -n velero get backupstoragelocations` and `kubectl -n velero describe backupstoragelocation default`. Then check the bucket, endpoint, region and keys. Read Velero's logs with `kubectl -n velero logs deploy/velero`.

### A backup ends as PartiallyFailed

A backup that sets `defaultVolumesToFsBackup` asks for volume files, which Velero can't copy without a node agent, so it fails in part. Run `kubectl -n velero get backups`, then `velero backup describe <backup> --details` to see the failed items. Turn `defaultVolumesToFsBackup` off for that backup or schedule.
