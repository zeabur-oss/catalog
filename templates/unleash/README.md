## Introduction

[Unleash](https://www.getunleash.io/) is a feature flag server. You put new code behind a flag, then turn it on or off for some or all users on a web page, without a new deployment.

This template runs the open-source edition of Unleash behind your domain, with its data in PostgreSQL. The admin account and the first two API tokens exist after the install.

## Getting started

1. In Zeabur OSS, open the `unleash` service. When **Overview** shows its replica as ready, the server is up. Its domain is on the **Networking** tab under **Public domains**, for example `unleash.example.com`.
2. Get the admin password. Open **Variables** and click the eye icon next to `UNLEASH_DEFAULT_ADMIN_PASSWORD`. Without Zeabur OSS, read Secret `unleash-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret unleash-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```
3. Open the domain and sign in. Enter `admin` in the **Email** field; it takes a user name as well.
4. Click **Create flag manually**, enter the name `new-checkout` and click **Create flag**. Open the flag and turn on the switch next to **development**.
5. Get a token for your app. Open `https://unleash.example.com/admin/api` and copy the token whose type is **BACKEND**. It starts with `default:development.`, so it reads the flags of the `development` environment.
6. Connect an app in the same project. Open the app's **Variables**, click **Edit**, and paste these lines into the name field:

   ```dotenv
   UNLEASH_URL=http://unleash:4242/api/
   UNLEASH_TOKEN=<the token you copied>
   ```

   In a Node.js app, run `npm install unleash-client` and read the flag:

   ```js
   const { startUnleash } = require('unleash-client');

   startUnleash({
     url: process.env.UNLEASH_URL,
     appName: 'my-app',
     customHeaders: { Authorization: process.env.UNLEASH_TOKEN },
   }).then((unleash) => {
     console.log(unleash.isEnabled('new-checkout'));
   });
   ```

   It prints `true`. For other languages, see [SDK overview](https://docs.getunleash.io/sdks) in the Unleash docs.

An app outside the project uses `https://unleash.example.com/api/` with the same token.

## Configuration

### Use a flag in the browser

Code that runs in a browser or a mobile app must use the token whose type is **FRONTEND**, because visitors can read it. The address is `https://unleash.example.com/api/frontend/`. See [Front-end API](https://docs.getunleash.io/concepts/front-end-api) in the Unleash docs.

### Go to production

Each flag has one switch for `development` and one for `production`. The two tokens from the install read `development` only. For your live app, open `https://unleash.example.com/admin/api`, click **New API token**, and select `production` under **Environment**.

### Change the password and add people

Open `https://unleash.example.com/profile/change-password` to change your password. The value in `unleash-secrets` is only used to create the account, so it does not change with it.

To add a person, click **Invite** at the top, then **Create invite link**, or click **Add new user** to choose the role yourself. Unleash sends no email until you set the `EMAIL_` variables, so give the link to the person yourself. See [Configure Unleash](https://docs.getunleash.io/deploy/configuring-unleash#configure-an-email-server) in the Unleash docs.

### Back up the data

All flags, users and tokens are in the `unleash-db` database. In the project, open `unleash-db`. Under **Backups**, set up S3 backups. To get a file instead, click **More** → **Export**. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.

## Troubleshooting

### The page shows 502 or does not load

Open the `unleash` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. On the first start it waits for the database, which takes about a minute. If the replica is not ready, open **Deployments** and switch to **Events**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs deployment/unleash` and the events with `kubectl -n <namespace> get events --sort-by=.lastTimestamp`.

### An app always gets false

Check that the flag is on in the environment of the token, which is the word between `:` and `.` in the token. An SDK asks for changes every few seconds, so a new value does not arrive at once. If the SDK logs an error 401, the token is incomplete or was deleted. Copy it again from `https://unleash.example.com/admin/api`.
