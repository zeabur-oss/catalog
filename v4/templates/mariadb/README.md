## Introduction

This template runs a MariaDB database managed by the MariaDB operator. You choose the version, the volume size and the resources when you create it. The volume uses the cluster's default StorageClass.

The template runs MariaDB 12.3, a long-term support series, on one image pinned by digest, and a new database gets the newest patch release that the catalog lists. When the catalog moves to a newer patch release, existing databases keep their image. Each one moves only when you update it. MariaDB 11.8 works too: set the version input to the 11.8 image, which must match the input's pattern, so it is `docker.io/mariadb:<version>@sha256:<digest>`.

The database is called `app`, and the user `app` owns it. The operator generates the passwords of `app` and `root`.

## Getting started

1. In Zeabur OSS, open the database in your project. When **Overview** shows it as ready, it is up. The database has no domain and no web page.
2. Apps in the same project connect to the Service named after the database, such as `mariadb`, on port `3306`, with database `app` and user `app`. Under **Overview**, the **Connections** section shows the **Host**, **Port**, **Database** and **Username**. Click **Show** next to the password to read it. To give an app these values as variables, click **Connect to a service** in the same section.
3. The operator keeps the password of `app` in Secret `<name>-app`, such as `mariadb-app`, key `password`. No service in the project reads it as a variable, so read it with kubectl:

   ```sh
   kubectl -n <namespace> get secret mariadb-app -o jsonpath='{.data.password}' | base64 -d
   ```

   The password of `root` is in Secret `<name>-root`, key `password`. Use `root` only to administer the server, not from apps.

## Configuration

### See which image a database runs

In Zeabur OSS, open the database. The version under **Overview** is the one it runs now. With kubectl:

```sh
kubectl -n <namespace> get mariadb <name> -o jsonpath='{.spec.image}'
```

### Update to a new patch release

In Zeabur OSS, open the database's settings. When the catalog lists a newer patch release of its version, the settings offer **Update to** that release. The database restarts on the new image, so a database with one member stops for a short time. Without Zeabur OSS, set `spec.image` of the MariaDB to the image with its digest. The operator keeps its default update strategy, `ReplicasFirstPrimaryLast`: it restarts the replicas one at a time and the primary last. See [Updates](https://github.com/mariadb-operator/mariadb-operator/blob/main/docs/updates.md) in the operator docs.

### Run more than one member

The template creates one member. To add replicas, set `spec.replicas` to the count and `spec.replication.enabled` to `true` on the MariaDB in one edit. The operator refuses either one without the other. In Zeabur OSS, change the members in the database's settings. See [Replication](https://github.com/mariadb-operator/mariadb-operator/blob/main/docs/replication.md) in the operator docs.

### Back up the data

In Zeabur OSS, open the database and go to **Backups** → **Set up backups** to back up on a schedule to an S3 bucket. To get a copy now, click **More** at the top right of the database page, then **Export**. The browser downloads a dump made by `mariadb-dump`. See [Set up S3 backups](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump).

### Move from 11.8 to 12.3

Back up the data first. Then set `spec.updateStrategy.mariadbAutoUpgradeEnabled` to `true` on the MariaDB, and after that set `spec.image` to the 12.3 image. The server runs `mariadb-upgrade` when it restarts. Moving back from 12.3 to 11.8 is not supported: restore a backup into a new 11.8 database instead. See [Server updates](https://github.com/mariadb-operator/mariadb-operator/blob/main/docs/updates.md#server-updates) in the operator docs and [Upgrading MariaDB](https://mariadb.com/docs/server/server-management/install-and-upgrade-mariadb/upgrading) in the MariaDB docs.
