## Introduction

[Mattermost](https://mattermost.com/) is a team chat server with channels, direct messages and file sharing. This template runs the Team Edition image, which Mattermost, Inc. releases under the MIT license.

This template runs on amd64 nodes only, because the image has no arm64 build. On a cluster with only arm64 nodes, the `mattermost` service stays pending.

This template runs one Mattermost behind your domain, with its own PostgreSQL database. Files are on a 10 GiB volume. An administrator account named `admin` is created at the first start. Joining needs an invitation, and plugins are off.

## Getting started

1. In Zeabur OSS, open the `mattermost` service. When **Overview** shows its replica as ready, the service is up. The first start takes a few minutes, because the database is set up first. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `chat.example.com`. The replica is ready, and the domain gets traffic, only after a setup container in the Pod has signed up `admin`.
2. Sign in as `admin`. Get the password from the `mattermost` service: open **Variables** and click the eye icon next to `ADMIN_PASSWORD`. Without Zeabur OSS, read Secret `mattermost-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret mattermost-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Change the password in Mattermost after you sign in. The template creates the account only once, so a later change to the Secret does not change the password.
4. Create your first team, then invite people to it.

## Configuration

### Set up email

Mattermost has no mail server by default, so email invitations, password resets and email notifications do not work until you set one. Sign in as `admin`, open the System Console, and fill in the SMTP settings under Environment. See [Environment configuration settings](https://docs.mattermost.com/administration-guide/configure/environment-configuration-settings.html) in the Mattermost docs.

### Back up and restore

- `mattermost-db` — Users, channels and messages.
- Volume `mattermost-data` at `/mattermost/data` — Message attachments and other uploads.
- Secret `mattermost-secrets` — `admin-password` is for initial setup. Keep the current administrator password separately if you changed it.

For an extra copy of `/mattermost/data`, use **Files** on `mattermost` while it is running. For a large folder, use kubectl instead.

```sh
kubectl -n <namespace> get pods
kubectl -n <namespace> cp <replica>:/mattermost/data ./mattermost-data
```

Open a past channel message and download its attachment.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

Open the `mattermost` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### The pod fails with exec format error

The Mattermost Team Edition image is published for amd64 only, so the `mattermost` service cannot run on an arm64 node.
