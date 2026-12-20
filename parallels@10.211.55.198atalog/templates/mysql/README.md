## Introduction

This template runs a MySQL 8.4 database that the MOCO operator manages. You choose the number of members, the volume size and the resources when you create it. With three or five members, one is the primary and the others are replicas that take over when it fails.

The template pins the MySQL image by digest, and the catalog moves it to the newest MySQL 8.4 patch release. A database that already runs keeps its image until you change the image on its `MySQLCluster`. MOCO then restarts the members one at a time, and waits until the cluster is healthy before it restarts the next one. A database with one member stops for a short time. MySQL cannot go back to an older image.

A Job named `<name>-app-setup`, such as `mysql-app-setup`, makes the database `app` and the user `app`, which has rights on that database only.

## Getting started

1. In Zeabur OSS, open the database in your project. When **Overview** shows it as ready, it is up. The database has no domain and no web page.
2. Apps in the same project connect to the Service named after the database with `moco-` before it and `-primary` after it, such as `moco-mysql-primary`, on port `3306`, with database `app` and user `app`. Under **Overview**, the **Connections** section shows the **Host**, **Port**, **Database** and **Username**. Click **Show** next to the password to read it. To give an app these values as variables, click **Connect to a service** in the same section.
3. The password of the user `app` is in Secret `<name>-app`, such as `mysql-app`, key `password`. Without Zeabur OSS, read it with kubectl:

   ```sh
   kubectl -n <namespace> get secret <name>-app -o jsonpath='{.data.password}' | base64 -d
   ```

   MOCO keeps its own administrator passwords in Secret `moco-<name>`, such as `moco-mysql`. Do not give them to apps.

## Configuration

### See which image a database runs

With kubectl, the `MySQLCluster` shows the image of its `mysqld` container:

```sh
kubectl -n <namespace> get mysqlcluster <name> -o jsonpath='{.spec.podTemplate.spec.containers[0].image}'
```

### Move to a newer patch release

Take a backup first. Then set the image of the `mysqld` container to the one in the newest release of this template, with its digest:

```sh
kubectl -n <namespace> patch mysqlcluster <name> --type=json \
  -p '[{"op":"replace","path":"/spec/podTemplate/spec/containers/0/image","value":"<image>"}]'
```

MOCO restarts the replicas first and the primary last, and moves the primary to another member before it restarts it. See [Upgrading mysqld](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/upgrading.md) and [RollingUpdate strategy](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/rolling-update-strategy.md) in the MOCO docs.

### Back up the data

In Zeabur OSS, open the database and go to **Backups** → **Set up backups** to back up on a schedule to an S3 bucket. To get a copy now, click **More** at the top right of the database page, then **Export**. The browser downloads a file made by `mysqldump`. See [Set up S3 backups](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump).

When you delete the `MySQLCluster`, MOCO deletes its volumes too. See [Deleting the cluster](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/usage.md#deleting-the-cluster) in the MOCO docs.

## Troubleshooting

### Apps cannot connect after the install

MOCO starts MySQL first, then the Job `<name>-app-setup` makes the user `app`. This takes a few minutes. Check the database with `kubectl -n <namespace> get mysqlcluster <name>` and the Job with `kubectl -n <namespace> get job <name>-app-setup`. See [Cluster status](https://github.com/cybozu-go/moco/blob/v0.37.0/docs/usage.md#cluster-status) in the MOCO docs.
