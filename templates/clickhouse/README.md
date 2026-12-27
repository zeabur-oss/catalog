## Introduction

[ClickHouse](https://clickhouse.com/) is a SQL database for analytics. It reads large tables of events, logs or metrics quickly, and most queries look like the SQL you know from PostgreSQL or MySQL.

This template runs one ClickHouse server with its tables on a volume. Apps in the same project connect to it with a password. It has no public domain.

## Getting started

1. In Zeabur OSS, open the `clickhouse` service. When **Overview** shows its replica as ready, the database is up.
2. Run your first query. Click **Terminal** at the top of the service page and start the client, which already knows the password:

   ```sh
   clickhouse-client
   ```

   Then create a table, add two rows and read them back:

   ```sql
   CREATE TABLE visits (time DateTime, page String) ENGINE = MergeTree ORDER BY time;
   INSERT INTO visits VALUES (now(), '/home'), (now(), '/pricing');
   SELECT page, count() FROM visits GROUP BY page;
   ```

   Type `exit` to leave the client.
3. Connect an app in the same project. Open the app's **Variables**, click **Edit**, and paste these lines into the name field. Your app may expect other names:

   ```dotenv
   CLICKHOUSE_URL=http://clickhouse:8123
   CLICKHOUSE_USER=default
   CLICKHOUSE_DATABASE=default
   ```

   After you apply them, click **Read a config file or secret**, select `clickhouse-secrets`, then **One key** and the key `password`, and name the variable `CLICKHOUSE_PASSWORD`.

   Most libraries use HTTP on port `8123`. For a client that speaks the native protocol, use the host `clickhouse` and port `9000`.
4. To see the password, open **Variables** of the `clickhouse` service and click the eye icon next to `CLICKHOUSE_PASSWORD`. Without Zeabur OSS, read Secret `clickhouse-secrets`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret clickhouse-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

## Configuration

### Query from your browser

ClickHouse has a small page for running queries. Forward its port to your computer:

```sh
kubectl -n <namespace> port-forward service/clickhouse 8123
```

Then open `http://localhost:8123/play`, enter the user `default` and the password at the top right, and run a query. See [HTTP interface](https://clickhouse.com/docs/interfaces/http) in the ClickHouse docs.

### Create a user for one app

The user `default` can change everything. For an app that needs one database, run this in `clickhouse-client` with a password of your own:

```sql
CREATE DATABASE shop;
CREATE USER shop IDENTIFIED BY '<password>';
GRANT ALL ON shop.* TO shop;
```

See [Access control and account management](https://clickhouse.com/docs/operations/access-rights) in the ClickHouse docs.

### Give it more memory

The template sets a limit of 4 GiB and keeps caches and import threads small. ClickHouse uses at most 90% of the limit. For large joins or a lot of data, open **Settings** → **Compute** and raise **Maximum memory**. See [Usage recommendations](https://clickhouse.com/docs/operations/tips) in the ClickHouse docs.

### Back up and restore

- Volume `clickhouse-data` at `/var/lib/clickhouse` — Tables and their definitions.
- Secret `clickhouse-secrets` — Clients need `password` to connect.

Pause ingestion but leave ClickHouse running for the SQL below. Back up every database and save users and grants separately.

ClickHouse writes a backup to S3 storage with one statement. Run it in `clickhouse-client`:

```sql
BACKUP DATABASE default TO S3('https://<endpoint>/<bucket>/clickhouse-1', '<access key>', '<secret key>');
```

Use a new folder name for each backup. `RESTORE DATABASE default FROM S3(...)` reads it back. See [Backup and restore](https://clickhouse.com/docs/operations/backup) in the ClickHouse docs.

Compare a table definition and the result of a familiar query.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

### What the server logs about itself

Query history in `system.query_log` is deleted after 7 days. The tables that ClickHouse fills with its own metrics and traces are turned off, so an idle server does not fill the volume. See [System tables](https://clickhouse.com/docs/operations/system-tables) in the ClickHouse docs.

## Troubleshooting

### A query fails with MEMORY_LIMIT_EXCEEDED

The query needs more memory than the server may use. Filter by the columns in the table's `ORDER BY`, read fewer columns, or raise **Maximum memory** as described above. The server keeps running.

### A client gets AUTHENTICATION_FAILED

The user is `default` and the password is the key `password` in `clickhouse-secrets`. A client that sends no password gets the same error.

### The service does not become ready

Open the `clickhouse` service in Zeabur OSS and read the **Logs** tab, then open **Deployments** and switch to **Events**. If Events show `OOMKilled`, raise **Maximum memory** under **Settings** → **Compute**. See [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
