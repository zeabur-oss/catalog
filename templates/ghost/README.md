## Introduction

[Ghost](https://github.com/TryGhost/Ghost) is a publishing platform for blogs and paid newsletters. This template runs Ghost 6 behind your domain, with a MySQL database that MOCO runs.

Ghost sends sign-in and system email through the SMTP server you entered in the install form.

## Getting started

1. In Zeabur OSS, open the `ghost` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**, for example `blog.example.com`. The admin is at `/ghost` on that domain.
2. The setup container creates the owner with the email you entered. The site accepts traffic once Ghost confirms the owner exists. To get the initial password, open **Variables** on the `ghost` service and click the eye icon next to `OWNER_PASSWORD`. Without Zeabur OSS, read Secret `ghost-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret ghost-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Open the admin page and sign in with the owner email and that password.

After an interruption, the container checks for an existing owner before trying again. Each request has a 10-second limit. After 10 minutes without confirmation, Kubernetes restarts the setup container. If you changed your password, use the current one.

The Secret `ghost-mysql-app`, key `password`, holds the password of the `ghost` MySQL user that Ghost connects as. MOCO keeps its own administrator passwords in `moco-ghost-mysql`.

## Configuration

### Send newsletters

SMTP only sends system email. To send a post as a newsletter, Ghost needs a bulk email provider, and Mailgun is the only one it supports. In the admin, open the email newsletter settings and enter your Mailgun API keys. See [Newsletters](https://docs.ghost.org/newsletters) and [Why do I have to set up Mailgun?](https://docs.ghost.org/faq/mailgun-newsletters).

### Back up and restore

- `ghost-mysql` — Posts, members and settings.
- Volume `ghost-data` at `/var/lib/ghost/content` — Images, themes and other uploads.
- Secret `ghost-mysql-app` — `password` must match the `ghost` MySQL account.
- Secret `ghost-secrets` — `admin-password` is for initial setup. Keep the current administrator password separately if you changed it.
- Secret selected by `smtpSecret` — If configured, keep `username` and `password` for system mail.

Stop Ghost during the backup so the files and database match:

1. On `ghost`, open **Settings** → **Backups**. Click **Back up this disk**. You do this once, and it needs K8up. See [Set up disk backups](https://oss.zeabur.com/docs/zeabur/configure/volumes/#set-up-disk-backups).
2. Under **Settings** → **Replicas and resources**, set **Replicas** to 0 for the service, or run `kubectl -n <namespace> scale statefulset/ghost --replicas=0`. Wait for the service to stop.
3. Open `ghost-mysql` and click **More** → **Export**.
4. Click **Back up now** for the disk. Review and apply the changes. Wait for the disk to show **Succeeded**.
5. When everything is backed up, set **Replicas** back to 1.

Ghost's JSON export includes posts and settings. It omits images on self-hosted sites. Scheduled backups of the database and the disk run at different times, so they may not match. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) in the Zeabur OSS docs and [Exporting content and data](https://ghost.org/help/exports/) in the Ghost docs.

After restoring, open an old post and check its image and theme.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

### Change the database password

Ghost reads the password from `ghost-mysql-app`, but MySQL keeps its own copy. If you change only the Secret, Ghost cannot connect. Change it in MySQL first, as `moco-writable`.

In Bash or zsh, replace `<namespace>` and run this block. Type the new password and press Enter. Nothing appears as you type. Use only letters (A–Z, a–z), digits, `_` and `-`.

```sh
(
  ns='<namespace>'
  IFS= read -rs new_password || exit 1
  case "$new_password" in ''|*[^a-zA-Z0-9_-]*) echo 'Use only A-Z a-z 0-9 _ -' >&2; exit 1 ;; esac
  {
    kubectl -n "$ns" get secret moco-ghost-mysql -o go-template='{{.data.WRITABLE_PASSWORD | base64decode}}{{"\n"}}' &&
    cat <<SQL
ALTER USER 'ghost'@'%' IDENTIFIED BY '$new_password';
SQL
  } | kubectl -n "$ns" exec -i moco-ghost-mysql-0 -c mysqld -- sh -ec '
    IFS= read -r MYSQL_PWD
    export MYSQL_PWD
    exec mysql -h127.0.0.1 -umoco-writable'
)
```

If the command succeeds, enter the same value for `password` in `ghost-mysql-app`, review and apply, and click **Restart** on the `ghost` service.

## Troubleshooting

### Ghost restarts after the install

Ghost cannot connect until MOCO has started MySQL and the job `ghost-mysql-app-setup` has made the `ghost` user. This takes a few minutes, and Ghost restarts until then. Check the database with `kubectl -n <namespace> get mysqlcluster ghost-mysql` and the job with `kubectl -n <namespace> get job ghost-mysql-app-setup`.

### Sign-in or system email fails with a connection timeout

Some hosts block outbound SMTP ports. Use the SMTP port that your provider and your network allow. See [Configuration](https://docs.ghost.org/config).

### The page shows 502 or does not load

Open the `ghost` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the service is slow or keeps reconnecting, open the **Usage** tab. **Near memory max** means the memory is close to the limit. Raise **Maximum memory** the same way. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs statefulset/ghost` and the events with `kubectl -n <namespace> get events --sort-by=.lastTimestamp`.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
