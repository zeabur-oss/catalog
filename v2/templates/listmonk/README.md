## Introduction

[Listmonk](https://listmonk.app/) is a newsletter and mailing list manager. You write campaigns, send them to lists of subscribers and track opens and clicks. Listmonk is released under the AGPL-3.0 license.

This template runs one Listmonk behind your domain, with its own PostgreSQL database. Uploaded images and files are on a 5 GiB volume. An administrator account named `admin` is created when the database is set up.

## Getting started

1. In Zeabur OSS, open the `listmonk` service. When **Overview** shows its replica as ready, the service is up. The first start takes a few minutes, because the database is set up first. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `news.example.com`.
2. Open `https://<your domain>/admin` and sign in as `admin`. Get the password from the `listmonk` service: open **Variables**, click `listmonk-secrets` under **From config files and secrets**, and click the eye icon next to `admin-password`. Without Zeabur OSS, read Secret `listmonk-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret listmonk-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Change the password in Listmonk after you sign in. The template creates the account only once, so a later change to the Secret does not change the password.
4. Open **Settings** → **General** and set **Root URL** to `https://<your domain>`. Listmonk puts this address in the links of its emails and subscription pages.

## Configuration

### Set up email

Listmonk has no mail server by default, so campaigns are not delivered until you add one. Open **Settings** → **SMTP**, enter the host and the login of your mail provider, and send a test email. See [Mail servers](https://listmonk.app/docs/configuration/#smtp) in the Listmonk docs.

### Back up the data

Listmonk keeps subscribers, lists and campaigns in the `listmonk-db` database. In the project, open `listmonk-db`. Under **Backups**, set up S3 backups. To get a file instead, click **More** → **Export**. Uploaded files are on the volume `listmonk-uploads`, mounted at `/listmonk/uploads`. Copy it with the **Files** tab of the `listmonk` service. For a large folder, use kubectl. `kubectl -n <namespace> get pods` lists the replica names:

```sh
kubectl -n <namespace> cp <replica>:/listmonk/uploads ./listmonk-uploads
```

See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.

## Troubleshooting

### The page shows 502 or does not load

Open the `listmonk` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
