## Introduction

[Keycloak](https://www.keycloak.org/) is a sign-in server. Your apps send people to it to sign in, and it keeps the accounts, passwords, one-time codes and sessions. It supports OpenID Connect, OAuth 2.0 and SAML.

This template runs one Keycloak server in production mode behind your domain, with its data in PostgreSQL. The administrator account exists after the install. Keycloak uses about 700 MiB of memory with a few users.

## Getting started

1. In Zeabur OSS, open the `keycloak` service. When **Overview** shows its replica as ready, the server is up. The first start prepares the server and the database, which takes one to two minutes. Its domain is on the **Networking** tab under **Public domains**, for example `auth.example.com`.
2. Get the administrator password. Open **Variables** and click the eye icon next to `KC_BOOTSTRAP_ADMIN_PASSWORD`. Without Zeabur OSS, read Secret `keycloak-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret keycloak-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```
3. Open the domain and sign in as `admin` with this password.
4. Create a realm for your users. Click **Manage realms**, then **Create realm**, enter `myapp` as the name and click **Create**. The realm `master` is only for administrators of Keycloak.
5. Add a user. Click **Users**, then **Create new user**, enter a user name and click **Create**. On the **Credentials** tab, click **Set password**. The person chooses a new password at the first sign-in.
6. Register your app. Click **Clients**, then **Create client**, enter `web` as **Client ID** and click **Next**. Turn on **Client authentication**, click **Next**, and enter the address of your app in **Valid redirect URIs**, for example `https://www.example.com/*`. Click **Save**. The **Client Secret** is on the **Credentials** tab.
7. Give your app these values. The names depend on your app or its library:

   ```dotenv
   OIDC_ISSUER=https://auth.example.com/realms/myapp
   OIDC_CLIENT_ID=web
   OIDC_CLIENT_SECRET=<the client secret>
   ```

To check the sign-in without an app, open `https://auth.example.com/realms/myapp/account` and sign in as the user.

## Configuration

### Replace the temporary administrator

Keycloak shows a warning at the top because the account `admin` is meant for the first setup only. Create your own:

1. Click **Manage realms** and select `master`. Click **Users**, then **Add user**, and create your account. Set its password on the **Credentials** tab.
2. On the **Role mapping** tab, click **Assign role**, then **Realm roles**, select `admin` and click **Assign**.
3. Sign out, sign in with your account, and delete the user `admin`.

The value in `keycloak-secrets` is only used to create the first account, so a restart does not bring `admin` back.

### Send email

Keycloak needs a mail server for password resets and email verification. In your realm, open **Realm settings** → **Email** and enter it. See [Configuring email for a realm](https://www.keycloak.org/docs/latest/server_admin/#_email) in the Keycloak docs.

### Change server options

Add an option as a variable on the **Variables** tab, for example `KC_LOG_LEVEL`. When you change a build option, such as `KC_FEATURES`, Keycloak prepares itself again at the next start, which adds about 20 seconds. See [All configuration](https://www.keycloak.org/server/all-config) in the Keycloak docs.

### Back up the data

Realms, users and settings are in the `keycloak-db` database. In the project, open `keycloak-db`. Under **Backups**, set up S3 backups. To get a file instead, click **More** → **Export**. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.

## Troubleshooting

### The page shows 502 or does not load

Open the `keycloak` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready after a few minutes, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

Without Zeabur OSS, read the logs with `kubectl -n <namespace> logs deployment/keycloak` and the events with `kubectl -n <namespace> get events --sort-by=.lastTimestamp`.

### Keycloak shows "Invalid parameter: redirect_uri"

The address that your app sends is not in **Valid redirect URIs** of the client. Copy the value of `redirect_uri` from the address bar and add it there.

### An app rejects the token because of the issuer

The issuer is always `https://<your domain>/realms/<realm>`, also for apps in the same project. Do not use `http://keycloak:8080` in the app. If you changed the domain of the service, set the variable `DOMAIN` to the new one.
