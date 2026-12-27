## Introduction

[Mailpit](https://mailpit.axllent.org/) is a test inbox. Your app sends its mail to Mailpit instead of a real mail server, and you read the messages on a web page. Use it in development and staging, so that test mail never reaches real people.

This template runs one Mailpit instance. The web page is behind your domain and a password. The SMTP server is only for services in the same project. Mailpit never passes mail on.

## Getting started

1. In Zeabur OSS, open the `mailpit` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**, for example `mailpit.example.com`.
2. Get the password. Open **Variables** and click the eye icon next to `UI_PASSWORD`. Without Zeabur OSS, read Secret `mailpit-secrets`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret mailpit-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. Open the domain. Your browser asks for a user name and a password. Enter `admin` and the password from step 2.
4. Point your app in the same project to Mailpit. It needs no user name, no password and no TLS. The names of the variables differ between apps, for example:

   ```sh
   SMTP_HOST=mailpit
   SMTP_PORT=1025
   SMTP_SECURE=false
   ```

5. Let your app send a mail to any address, such as `test@example.com`. It appears on the page at once.

## Configuration

### Read the mail in automated tests

The API gives your tests the messages. It uses the same user and password:

```sh
curl -u 'admin:<password>' https://mailpit.example.com/api/v1/messages
```

See the [API documentation](https://mailpit.axllent.org/docs/api-v1/).

### Keep more messages

Mailpit keeps the newest 500 messages. To keep more, change `MP_MAX_MESSAGES` of the `mailpit` service under **Variables** and restart it. The messages are on a volume of 2 GiB, so they are still there after a restart. See [Runtime options](https://mailpit.axllent.org/docs/configuration/runtime-options/).

### Back up and restore

- Volume `mailpit-data` at `/data` — SQLite inbox `mailpit.db` and its companion files.
- Secret `mailpit-secrets` — The web inbox and API require `password`.

Pause SMTP clients and stop Mailpit to avoid an inconsistent SQLite copy.

Open an old message and compare its subject and body.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The app cannot send mail

The app must be in the same project as Mailpit. Check that it uses host `mailpit`, port `1025`, and neither TLS, STARTTLS nor a user name.

### The page shows 502 or does not load

Open the `mailpit` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
