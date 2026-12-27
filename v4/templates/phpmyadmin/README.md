## Introduction

[phpMyAdmin](https://www.phpmyadmin.net/) is a web interface for MariaDB and MySQL. You browse tables, run SQL, and import or export data from your browser.

This template runs phpMyAdmin behind your domain and connects it to one database server, by default the `mariadb` service that the MariaDB template creates in the same project. phpMyAdmin has no accounts of its own. You sign in with a user of the database.

## Getting started

1. Create the database first, for example with the MariaDB template. In the install form of phpMyAdmin, keep **Database host** as `mariadb`, or enter the service name of your database.
2. In Zeabur OSS, open the `phpmyadmin` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `phpmyadmin.example.com`.
3. Sign in with a database user and its password. For the MariaDB template, the user is `app`, and its password is in Secret `mariadb-app`, key `password`. Open the database in Zeabur OSS and click **Show** next to the password under **Connections**. Without Zeabur OSS, use kubectl:

   ```sh
   kubectl -n <namespace> get secret mariadb-app -o jsonpath='{.data.password}' | base64 -d
   ```

   The user `app` can change only the database `app`. To administer the whole server, sign in as `root` with the password in Secret `mariadb-root`.

4. Secret `phpmyadmin-secrets` holds `blowfish-secret`, the key that phpMyAdmin encrypts its sign-in cookie with. You do not need it for daily use. If you change it, everyone has to sign in again.

## Configuration

### Connect to another database

phpMyAdmin connects only to the server in the install form. To use another one, change `PMA_HOST` and `PMA_PORT` of the `phpmyadmin` service and restart it. In Zeabur OSS, change them under **Variables**.

### Keep the sign-in page private

Anyone who opens your domain can try to sign in. Use strong passwords, and sign in with a user that has only the rights you need. When you do not use phpMyAdmin, scale the service to zero replicas.

### Import large files

phpMyAdmin accepts uploads up to 64 MB. To allow larger files, change `UPLOAD_LIMIT` of the `phpmyadmin` service, for example to `256M`, and restart it. Large imports also need more memory. Raise **Maximum memory** under **Settings** → **Compute**.

### Back up the data

phpMyAdmin keeps no data. Your data is in the database. Back it up as the database template describes, or use **Export** in phpMyAdmin.

## Troubleshooting

### The page shows 502 or does not load

Open the `phpmyadmin` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If it is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### Sign-in fails

`Cannot log in to the MySQL server` means the user or the password is wrong. `mysqli::real_connect(): (HY000/2002)` means phpMyAdmin cannot reach the server. Check that the database is ready and that `PMA_HOST` and `PMA_PORT` match its service name and port.
