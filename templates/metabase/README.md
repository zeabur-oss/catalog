## Introduction

[Metabase](https://www.metabase.com/) lets people ask questions about your data and put the answers on dashboards, without writing SQL. It reads from the databases you connect to it.

This template runs the open-source edition of Metabase behind your domain, with its own PostgreSQL database for its settings, questions and dashboards. A setup job creates the first administrator at deploy time.

## Getting started

1. In Zeabur OSS, open the `metabase` service. When **Overview** shows its replica as ready, the service is up. The first start can take several minutes while Metabase prepares its database. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `metabase.example.com`.
2. A setup job creates the administrator from the email you entered in the install form, so there is no setup wizard. Get the password with kubectl from Secret `metabase-secrets`, key `admin-password`:

   ```sh
   kubectl -n <namespace> get secret metabase-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Sign in with that email and password. Change the password in Metabase if you like. Metabase reads the Secret only when it creates the account, so a later change to the Secret does not change the password.
4. In **Admin settings**, open **Databases**, and click **Add a database** to connect your first data source.

## Configuration

### Keep the encryption key

Metabase encrypts the connection details of the databases you add with the key in `metabase-secrets`, key `encryption-key`. Keep a copy. If the Secret is lost, Metabase cannot read those details again, and you enter them again. See [Encrypting your database connection](https://www.metabase.com/docs/v0.65/databases/encrypting-details-at-rest) in the Metabase docs.

### Connect your data

Give Metabase a database user that can only read. See [Adding and managing databases](https://www.metabase.com/docs/v0.65/databases/connecting) in the Metabase docs.

### Back up and restore

- `metabase-db` — Questions, dashboards, accounts and settings. Back up connected databases separately.
- Secret `metabase-secrets` — Saved database connections need `encryption-key` to decrypt their credentials.

Keep `metabase-setup` from running until the data is in place.

Run a saved question against a restored data source.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `metabase` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### The setup wizard shows up

The setup job did not finish. Create the administrator in the wizard yourself, then check the logs of the `metabase-setup` job. Metabase allows the setup call only while it has no user.
