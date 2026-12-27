## Introduction

[WordPress](https://wordpress.org/) is a website and blog engine. This template runs WordPress with its own MariaDB database, behind your domain. Your files and uploads are kept on a volume, and the database is on its own 10Gi volume.

The site is already installed. The owner account `admin` is created for you, with the administrator email you entered in the install form. Uploads up to 256 MB are allowed.

## Getting started

1. In Zeabur OSS, open the `wordpress` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**; it is the domain you entered in the install form.
2. Sign in at `https://<your domain>/wp-admin` as `admin`. Open **Variables** and click the eye icon next to `WORDPRESS_ADMIN_PASSWORD`. Without Zeabur OSS, read Secret `wordpress-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret wordpress-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. The database is MariaDB. In your project it is the `mariadb` database. WordPress reaches it at Service `mariadb`, port `3306`, with database `zeabur` and user `wordpress`. Connections use TLS. The passwords are in the same Secret, keys `database-password` and `database-root-password`. On **Variables**, the first one is `WORDPRESS_DB_PASSWORD`. Read both with kubectl:

   ```sh
   kubectl -n <namespace> get secret wordpress-secrets -o jsonpath='{.data.database-password}' | base64 -d
   kubectl -n <namespace> get secret wordpress-secrets -o jsonpath='{.data.database-root-password}' | base64 -d
   ```

4. The same Secret also holds the keys and salts that WordPress uses to sign its login cookies: `auth-key`, `secure-auth-key`, `logged-in-key`, `nonce-key`, `auth-salt`, `secure-auth-salt`, `logged-in-salt` and `nonce-salt`. You do not need them to use the site. Read one with the same command, for example `{.data.auth-key}`.

## Configuration

### Change the admin password

After you sign in, go to Users, All Users, and click your user name. Under New Password, click Generate Password or type your own, then click Update User. The new password works at once. The value in `wordpress-secrets` is used only for the first install, so it does not change. See [Reset your password](https://wordpress.org/documentation/article/reset-your-password/).

### Choose a theme and add plugins

Go to Appearance, Themes to change the look of your site, and to Plugins to add features. See [First steps with WordPress](https://wordpress.org/documentation/article/first-steps-with-wordpress/).

### Set the address format of your pages

Go to Settings, Permalinks, pick a structure and click Save Changes. See [Settings Permalinks screen](https://wordpress.org/documentation/article/settings-permalinks-screen/).

### Back up and restore

- `mariadb` — Database `zeabur` with posts, users and settings.
- Volume `wordpress-data` at `/var/www/html` — Site files, including uploads, themes and plugins in `wp-content`.
- Secret `wordpress-secrets` — `database-password` connects WordPress to MariaDB. Keep all signing keys and salts, including `auth-key` and `auth-salt`, to preserve logins.
- Secret `wordpress-tls` — If you reuse the certificate, keep `tls.crt` and `tls.key` together for HTTPS.

Stop WordPress during the backup so the files and database match:

1. On `wordpress`, open **Settings** → **Backups**. Click **Back up this disk**. You do this once, and it needs K8up. See [Set up disk backups](https://oss.zeabur.com/docs/zeabur/configure/volumes/#set-up-disk-backups).
2. Under **Settings** → **Replicas and resources**, set **Replicas** to 0 for the service, or run `kubectl -n <namespace> scale deployment/wordpress --replicas=0`. Wait for the service to stop.
3. Open `mariadb` and click **More** → **Export**.
4. Click **Back up now** for the disk. Review and apply the changes. Wait for the disk to show **Succeeded**.
5. When everything is backed up, set **Replicas** back to 1.

Scheduled backups of the database and the disk run at different times, so they may not match. See [Set up S3 backups](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump).

After restoring, open an old post and check its images, theme and plugins.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

In Zeabur OSS, open the `wordpress` service. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica keeps restarting, open **Deployments**, then **Events**. If the events show `OOMKilled`, raise **Maximum memory** in **Settings** → **Compute**. See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/).

If the domain or its certificate stays pending, see [Add public domains and HTTPS](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting).
