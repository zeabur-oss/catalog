## Introduction

This template runs a MongoDB replica set that the Percona Operator for MongoDB manages. You choose the version, the number of members, the volume size and the resources when you create it, and whether the operator updates the database by itself. The volumes use the cluster's default StorageClass.

The default is MongoDB 8.0, one Percona Server for MongoDB image pinned by digest, the patch release that Percona recommends for the operator version the catalog installs. MongoDB 7.0 works too: set the version input to the 7.0 image of the same Percona release, with its digest, and set the automatic updates input to `7.0-recommended` or `disabled`. The members input takes `1`, `3` or `5`.

The database is called `app`, and the user `app` has read and write rights on it only. The operator generates the passwords of `app` and of its own system users.

### Before you install

- Percona Server for MongoDB is under the SSPL-1.0 license, which is not OSI-approved. Read section 13 of the [license](https://www.mongodb.com/legal/licensing/server-side-public-license) before you offer the database to others.
- The operator image, which each member runs as its init container, is built on UBI 10 and needs an x86-64-v3 CPU on amd64 nodes.
- Each member needs its own node: the operator keeps two members of a replica set off the same node. Choose three or five members only on a cluster with that many nodes.

## Getting started

1. In Zeabur OSS, open the database in your project. When **Overview** shows it as ready, it is up. The database has no domain and no web page.
2. Apps in the same project connect to the Service named after the database with `-rs0` added, such as `mongodb-rs0`, on port `27017`, with database `app` and user `app`. Under **Overview**, the **Connections** section shows the **Host**, **Port**, **Database** and **Username**. Click **Show** next to the password to read it. To give an app these values as variables, click **Connect to a service** in the same section. A connection string looks like this:

   ```text
   mongodb://app:<password>@mongodb-rs0:27017/app?replicaSet=rs0&authSource=app
   ```

3. The operator keeps the password of `app` in Secret `<name>-custom-user-secret`, such as `mongodb-custom-user-secret`, key `app`. Without Zeabur OSS, read it with kubectl:

   ```sh
   kubectl -n <namespace> get secret mongodb-custom-user-secret -o jsonpath='{.data.app}' | base64 -d
   ```

   The operator keeps the passwords of its system users, such as `databaseAdmin`, in Secret `<name>-secrets`. Do not give them to apps.

## Configuration

### Automatic updates

The input **Automatic updates** sets `spec.upgradeOptions.apply` of the `PerconaServerMongoDB`:

- `8.0-recommended` and `7.0-recommended` turn updates on. Use the one for the version you set. At the first start, and then every day at 02:00 UTC, the operator asks Percona's version service (`check.percona.com`) for the recommended patch release of that major version, and sets `spec.image` to it. The image it sets has a tag and no digest. The request sends the database's ID, the Kubernetes version, the platform, the cluster size and which features are on. If you choose another major version here than in **MongoDB version**, the database starts on the major version of this input.
- `disabled` turns updates off. The operator sends nothing to Percona, and the database keeps its image until you update it. The catalog component turns off the operator's telemetry.

To turn updates on or off later, change `spec.upgradeOptions.apply`. In Zeabur OSS, use the database's settings. See [Upgrade the database](https://docs.percona.com/percona-operator-for-mongodb/update-db.html) in the operator docs.

When the image changes, the operator's `SmartUpdate` restarts the secondaries one at a time, then steps the primary down and restarts it. A database with one member stops for a short time.

### See which image a database runs

In Zeabur OSS, open the database. The version under **Overview** is the one it runs now. With kubectl:

```sh
kubectl -n <namespace> get perconaservermongodb <name> -o jsonpath='{.spec.image}'
```

### Update to a new patch release

With automatic updates off, open the database's settings in Zeabur OSS. When the catalog lists a newer patch release of its version, the settings offer **Update to** that release. Without Zeabur OSS, set `spec.image` of the `PerconaServerMongoDB` to the image with its digest. Use only versions that Percona's version service lists for the operator version, at `https://check.percona.com/versions/v1/psmdb-operator/1.23.1`.

### Back up and restore

- `mongodb` — Collections, documents and indexes in the replica set.
- Secret `mongodb-custom-user-secret` — `app` holds the application password. MongoDB restores reuse the original user Secrets, including `mongodb-secrets` for system accounts.

Connect as `app` and fetch an existing document by ID.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

### Move from 7.0 to 8.0

Back up the data first. Then set `spec.image` to the 8.0 image, and, with automatic updates on, `spec.upgradeOptions.apply` to `8.0-recommended` in the same edit. The template sets `spec.upgradeOptions.setFCV` to `false`, so the feature compatibility version stays 7.0 until you raise it. See [Upgrade the database](https://docs.percona.com/percona-operator-for-mongodb/update-db.html) in the operator docs and [Upgrade a replica set to 8.0](https://www.mongodb.com/docs/manual/release-notes/8.0-upgrade-replica-set/) in the MongoDB docs.
