## Introduction

[SeaweedFS](https://github.com/seaweedfs/seaweedfs) is a distributed file and object store. This template runs it as S3-compatible object storage, managed by the SeaweedFS operator: one master, one volume server, one filer and one S3 gateway, each in a Pod of its own. The storage is named `files`. You choose the size of the volume that holds the objects.

The image is pinned by digest in the template. A new SeaweedFS release reaches new storage when the catalog updates the template. Existing storage moves only when you change its image. Each server then restarts, one Pod at a time, and S3 stops for a short time.

The S3 gateway asks for a key from the first start. The template generates an administrator key that can do everything on every bucket.

## Getting started

1. In Zeabur OSS, open the object storage in your project. When it shows as ready, it is up. It has no domain and no web page.
2. Apps in the same project connect to the Service named after the storage with `-s3` added, such as `files-s3`, on port `8333`, with `http://files-s3:8333` as the S3 endpoint. Use path-style requests and any region, such as `us-east-1`.
3. Get the administrator key. It is in Secret `seaweedfs-secrets`: key `access-key` holds the access key ID and key `secret-key` the secret access key. With kubectl:

   ```sh
   kubectl -n <namespace> get secret seaweedfs-secrets -o jsonpath='{.data.access-key}' | base64 -d
   kubectl -n <namespace> get secret seaweedfs-secrets -o jsonpath='{.data.secret-key}' | base64 -d
   ```

4. Create a bucket with that key, for example with the AWS CLI from a Pod in the project:

   ```sh
   aws --endpoint-url http://files-s3:8333 s3 mb s3://my-bucket
   ```

## Configuration

### Give an app a key of its own

Keep the administrator key for yourself, and give each app a key that reaches only its buckets. Create the identities and policies with the `S3Identity`, `S3Credentials`, `S3Policy` and `S3PolicyBinding` objects of the SeaweedFS operator, or with the IAM API of the gateway. See [S3 Configuration](https://github.com/seaweedfs/seaweedfs/wiki/S3-Configuration) in the SeaweedFS wiki.

### Use the AWS CLI or an SDK

SeaweedFS answers the common S3 calls. Set the endpoint to the `-s3` Service and turn on path-style addressing. See [AWS CLI with SeaweedFS](https://github.com/seaweedfs/seaweedfs/wiki/AWS-CLI-with-SeaweedFS) and [Amazon S3 API](https://github.com/seaweedfs/seaweedfs/wiki/Amazon-S3-API) for the calls it supports.

### Back up and restore

- `files` — Every bucket and its access policies. The filer stores metadata and the volume server stores file contents.
- Secret `seaweedfs-secrets` — The S3 gateway needs `access-key` and `secret-key` for administrator access.

1. Pause writes from S3 clients.
2. Copy each bucket to separate storage with `aws s3 sync` or `rclone`. Save version history separately if needed.
3. Recreate the buckets and policies before copying objects back.

Compare object names and checksums in a restored bucket.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### Writes to a new bucket fail

SeaweedFS writes each bucket to volumes of its own, 100 MB each, and the template allows ten volumes for each GiB of storage. Each new bucket takes 7 volumes, so a small storage holds a few buckets only. Make the storage larger, or use fewer buckets. See [Volume Management](https://github.com/seaweedfs/seaweedfs/wiki/Volume-Management) in the SeaweedFS wiki.

### The S3 gateway does not start

The operator starts the gateway after the master, volume and filer servers are ready. Check the Seaweed and its Pods. See the [SeaweedFS operator](https://github.com/seaweedfs/seaweedfs-operator) for what each server needs:

```sh
kubectl -n <namespace> get seaweed files
kubectl -n <namespace> get pods -l app.kubernetes.io/instance=files
```

### Requests fail with AccessDenied

Every request needs a key. Check that the client sends the access key and the secret key from `seaweedfs-secrets`, or an app key that has rights on the bucket. See [S3 Credentials](https://github.com/seaweedfs/seaweedfs/wiki/S3-Credentials) in the SeaweedFS wiki.
