## Introduction

This template runs a PostgreSQL database managed by the CloudNativePG operator. You choose the major version, the number of members, the volume size and the resources when you create it.

The database image comes from the PostgreSQL image catalog that the CloudNativePG component ships, not from this template. When you upgrade the CloudNativePG component, the catalog moves to the newest patch release of each major version. Every database that uses it restarts one member at a time onto the new image. A database with one member stops for a short time. Moving to another major version is not automatic: dump the data and restore it into a new database.

The database is called `app` and is owned by the user `app`.

## Getting started

1. In Zeabur OSS, open the database in your project. When **Overview** shows it as ready, it is up. The database has no domain and no web page.
2. Apps in the same project connect to the Service named after the database with `-rw` added, such as `postgresql-rw`, on port `5432`, with database `app` and user `app`. Under **Overview**, the **Connections** section shows the **Host**, **Port**, **Database** and **Username**. Click **Show** next to the password to read it. To give an app these values as variables, click **Connect to a service** in the same section.
3. The operator also creates Secret `<name>-app`, such as `postgresql-app`. No service in the project reads it as a variable, so read it with kubectl. The password is in key `password`:

   ```sh
   kubectl -n <namespace> get secret postgresql-app -o jsonpath='{.data.password}' | base64 -d
   ```

   Key `uri` holds a ready connection string:

   ```sh
   kubectl -n <namespace> get secret postgresql-app -o jsonpath='{.data.uri}' | base64 -d
   ```

   There is no superuser login. Use the connection string from an app or a client pod inside the project.

## Configuration

### See which image a database runs

In Zeabur OSS, open the database. The version under **Overview** is the one it runs now. With kubectl, the Cluster shows the image of its pods:

```sh
kubectl -n <namespace> get cluster <name> -o jsonpath='{.status.image}'
```

### Choose when the patch release arrives

A database follows the image catalog, so it restarts when the CloudNativePG component is upgraded. Read the plan of the upgrade first: it lists the databases that restart, and marks those with one member. To keep a database on one image, set `spec.imageName` on its Cluster to the image you want, with its digest. The Cluster then no longer follows the catalog. See [Image catalog](https://cloudnative-pg.io/docs/devel/image_catalog/) in the CloudNativePG docs.

### Back up the data

In Zeabur OSS, open the database and go to **Backups** → **Set up backups** to back up on a schedule to an S3 bucket. PostgreSQL backups need the Barman Cloud plugin. To get a copy now, click **More** at the top right of the database page, then **Export**. The browser downloads a `.dump` file made by `pg_dump --format=custom`. See [Set up S3 backups](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump).

### Move to another major version

Create a new database with the major version you want, then copy the data over with `pg_dump` and `pg_restore`. See [Upgrading](https://www.postgresql.org/docs/current/upgrading.html) in the PostgreSQL docs.
