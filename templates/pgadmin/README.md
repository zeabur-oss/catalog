## Introduction

[pgAdmin](https://www.pgadmin.org/) is a web page for PostgreSQL. You look into tables, edit rows, run SQL and make backups in the browser, without opening the database to the internet.

This template runs one pgAdmin behind your domain. The administrator account exists from the start and nobody can sign up. The PostgreSQL that you name in the install form is already in the list.

## Getting started

1. In Zeabur OSS, open the `pgadmin` service. When **Overview** shows its replica as ready, pgAdmin is up. The first start takes about a minute. Its domain is on the **Networking** tab under **Public domains**.
2. Get the password of the administrator. Open **Variables** and click the eye icon next to `PGADMIN_DEFAULT_PASSWORD`. Without Zeabur OSS, read Secret `pgadmin-secrets`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret pgadmin-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. Open the domain. Sign in with the email address from the install form and this password.
4. In the tree on the left, open **Servers** and click your database. pgAdmin asks for the password of the database user `app`. For a database made with the PostgreSQL template, open the database in Zeabur OSS and click **Show** next to the password under **Connections** on its **Overview** tab. You can also read it with kubectl:

   ```sh
   kubectl -n <namespace> get secret postgresql-app -o jsonpath='{.data.password}' | base64 -d
   ```

   Select **Save Password** to be asked only once.
5. To run SQL, select the database `app` in the tree and open **Tools** → **Query Tool**.

## Configuration

### Your database has another name or user

The list expects the database `app` and the user `app`. To change them, right-click the server in pgAdmin, open **Properties** and change **Maintenance database** and **Username** on the **Connection** tab.

### Add another database

Right-click **Servers** and open **Register** → **Server**. Enter any name, then fill in the **Connection** tab with the host, the port, the database and the user. For a database in the same project, the host is its Service name, such as `postgresql-rw`. For one in another project, add the project's namespace, such as `postgresql-rw.<namespace>`.

### Change your password

Click your email address at the top right, then **Change pgAdmin Password**. The generated password in Secret `pgadmin-secrets` no longer works after that.

### Turn on two-factor sign-in

Click your email address at the top right, then **Two-Factor Authentication**, and add an authenticator app.

### Add another person

Click your email address at the top right, then **User Management**, and add a user. Each person has their own list of servers and saved passwords.

### Back up and restore

- Volume `pgadmin-data` at `/var/lib/pgadmin` — Accounts and saved server connections. Back up the PostgreSQL servers separately.
- Secret `pgadmin-secrets` — `password` is the initial password. Keep your current password for the restored account.

Stop `pgadmin` before copying its SQLite settings database to avoid an inconsistent copy.

Sign in and compare the saved server list.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### pgAdmin cannot connect to the database

If the message says that the name cannot be resolved, the host is wrong: compare it with the **Host** under **Connections** of the database. If it says `password authentication failed`, check the user and the password. A database of another project can also refuse the connection because of its network rules.

### You forgot the password or the account is locked

After ten wrong passwords the account locks. Open the **Terminal** of the `pgadmin` service and run these commands with your email address and a new password:

```sh
/venv/bin/python3 /pgadmin4/setup.py update-user you@example.com --password 'new-password'
/venv/bin/python3 -c "import sqlite3; c = sqlite3.connect('/var/lib/pgadmin/pgadmin4.db'); c.execute('UPDATE user SET locked = 0, login_attempts = 0'); c.commit()"
```

### The page shows 502 or does not load

Open the `pgadmin` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
