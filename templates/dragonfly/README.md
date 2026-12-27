## Introduction

This template runs a Dragonfly database managed by the Dragonfly Operator. Dragonfly is an in-memory store that speaks the Redis protocol, so Redis clients and libraries work with it. You choose the number of members, the snapshot volume size and the resources when you create it.

The Dragonfly image comes from the Dragonfly Operator component, not from this template. When you upgrade the component to a release with a new Dragonfly image, every database from this template restarts onto it: the replicas first, the master last. A database with one member stops for a short time.

Dragonfly is under the BUSL-1.1 license, which is not open source. You may not offer it to others as a hosted service or as an in-memory data store product. See the [license](https://github.com/dragonflydb/dragonfly/blob/main/LICENSE.md).

## Getting started

1. In Zeabur OSS, open the database in your project. When **Overview** shows it as ready, it is up. The database has no domain and no web page.
2. Apps in the same project connect to the Service named after the database, such as `dragonfly`, on port `6379`, with the password and no user name. Under **Overview**, the **Connections** section shows the **Host** and **Port**. Click **Show** next to the password to read it. To give an app these values as variables, click **Connect to a service** in the same section.
3. The password is in Secret `<name>-auth`, such as `dragonfly-auth`, key `password`. To read it with kubectl:

   ```sh
   kubectl -n <namespace> get secret <name>-auth -o jsonpath='{.data.password}' | base64 -d
   ```

   A client connects with a URL such as `redis://:<password>@dragonfly:6379`.

## Configuration

### See which image a database runs

With kubectl, the StatefulSet of the database shows the image of its pods:

```sh
kubectl -n <namespace> get statefulset <name> -o jsonpath='{.spec.template.spec.containers[0].image}'
```

### Choose when a new image arrives

A database follows the Dragonfly Operator component, so it restarts when that component is upgraded to a new Dragonfly image. Read the plan of the upgrade first. To keep a database on one image, set `spec.image` on its Dragonfly to the image you want, with its digest. The database then no longer follows the component. See [Dragonfly configuration](https://www.dragonflydb.io/docs/managing-dragonfly/operator/dragonfly-configuration) in the Dragonfly docs.

### Snapshots

Each member saves a snapshot to its volume every hour and when it stops, and loads the newest one when it starts. The snapshots are not a backup: they are on the same volume as the member. Zeabur OSS offers no backups for Dragonfly. See [Saving backups](https://www.dragonflydb.io/docs/managing-dragonfly/backups) in the Dragonfly docs.

### Memory and threads

Dragonfly runs one thread per CPU, and each thread needs at least 256 MB of data limit. With 2 CPUs per member, set the data limit to at least `512mb`, and the memory per member above the data limit, such as `768Mi`. See [Flags](https://www.dragonflydb.io/docs/managing-dragonfly/flags) in the Dragonfly docs.

### Back up and restore

- `dragonfly` — Each member keeps snapshots on its own volume. Use the mount path shown for that member.
- Secret `dragonfly-auth` — Clients need `password` to connect.

Skip snapshots for a rebuildable cache. Otherwise pause writes and save the next completed snapshot outside the cluster. Dragonfly has no **Backups** tab.

Put the snapshot on an empty member volume before startup.

Check a known key’s value and expiration.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)
