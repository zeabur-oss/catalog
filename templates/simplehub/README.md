## Introduction

[SimpleHub](https://github.com/jwy87/SimpleHub) is a dashboard for AI API relay sites, such as New API, Veloera, DoneHub, and VOAPI. It checks the balance and the model list of each site on a schedule, runs daily check-ins, and emails you when models change. Its interface is in Chinese.

This template runs SimpleHub behind your domain, with its SQLite database on a volume. The administrator account is created on the first start, and there is no sign-up.

## Getting started

1. In Zeabur OSS, open the `simplehub` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `simplehub.example.com`.
2. Sign in with the administrator email you entered in the install form. The password is the value of key `admin-password`. Get it from the `simplehub` service: open **Variables** and click the eye icon next to `ADMIN_PASSWORD`. Without Zeabur OSS, use kubectl:

   ```sh
   kubectl -n <namespace> get secret simplehub-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Add your relay sites. See Configuration.

Secret `simplehub-secrets` also holds `jwt-secret`, which signs sign-in tokens, and `encryption-key`, which encrypts the site credentials in the database. You do not need them for daily use. Do not change `encryption-key`, or SimpleHub cannot read the credentials it stored.

## Configuration

### Add sites

Click the button to add a site, and enter its URL, its type, and an access token or API key from that site. Group sites into categories to check them together. Set the global check time in the schedule settings. Schedule times default to China Standard Time (UTC+8).

### Email notifications

SimpleHub sends email through [Resend](https://resend.com/). Enter a Resend API key and the addresses in the email settings.

### Change the admin password

SimpleHub has no page to change the password. Set a new value for `admin-password` in `simplehub-secrets` and restart the service. Then open a terminal in the `simplehub` service and run:

```sh
node -e 'const b=require("bcryptjs");const{PrismaClient}=require("@prisma/client");const p=new PrismaClient();b.hash(process.env.ADMIN_PASSWORD,10).then(h=>p.user.update({where:{email:process.env.ADMIN_EMAIL},data:{passwordHash:h}})).then(()=>console.log("updated")).finally(()=>p.$disconnect())'
```

The command prints `updated`.

### Back up and restore

- Volume `simplehub-data` at `/app/data` — SQLite database `db.sqlite` with sites and credentials.
- Secret `simplehub-secrets` — `encryption-key` decrypts site credentials.

For an extra copy, download `/app/data` from **Files** while `simplehub` runs. Stop it for a full disk backup because a live SQLite copy can be inconsistent.

Check that a saved site can authenticate against a test endpoint.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `simplehub` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If it is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### The sign-in fails

The account is created only on the first start, with the email and password at that time. If you changed `admin-password` later, run the command in Change the admin password.

### A site check fails

Open the site to see the request details and the error of its last check. Check the URL, the site type, and the token. If the site is only reachable through a proxy, set the proxy on the site.
