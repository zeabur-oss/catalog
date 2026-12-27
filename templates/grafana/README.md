## Introduction

[Grafana](https://grafana.com/oss/grafana/) turns metrics, logs and other data into dashboards and alerts. It reads the data from the data sources you connect, such as Prometheus, Loki or a SQL database.

This template runs one Grafana behind your domain. It has its own PostgreSQL database. Sign-up is off, and an administrator account named `admin` is created at the first start.

## Getting started

1. In Zeabur OSS, open the `grafana` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `grafana.example.com`.
2. Sign in as `admin`. Get the password from the `grafana` service: open **Variables** and click the eye icon next to `GF_SECURITY_ADMIN_PASSWORD`. Without Zeabur OSS, read Secret `grafana-secrets`, key `admin-password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret grafana-secrets -o jsonpath='{.data.admin-password}' | base64 -d
   ```

3. Change the password in Grafana after you sign in. Grafana reads the Secret only when it creates the account, so a later change to the Secret does not change the password.
4. Open **Connections**, then **Data sources**. The stores you named in the install form are already there. Select one and click **Test** at the bottom of its page to see that Grafana reaches it. To look at the data, open **Explore** and choose the store at the top.
5. To add another store, click **Add new data source** on the same page. The README of each store template says which type, address and password to enter.

## Configuration

### Change a data source from the install form

Grafana reads these data sources from ConfigMap `grafana-datasources` at each start, so its web page does not let you change them. Open the project's **Objects** page, open the ConfigMap, switch to the YAML view and click **Edit**. Each data source is one file. Change it, or remove the file to remove the data source, then review and apply. Then click **Restart** at the top of the `grafana` service page. See [Provision Grafana](https://grafana.com/docs/grafana/v13.3/administration/provisioning/) in the Grafana docs.

### Keep the encryption key

Grafana encrypts the passwords and tokens of data sources and alert contact points with the key in `grafana-secrets`, key `secret-key`. Keep a copy. If the Secret is lost, Grafana cannot read those values again, and you enter them again.

### Create a service account token

Open **Administration**, then **Users and access**, then **Service accounts**. Create an account, select it, and click **Add service account token**. Send the token as a Bearer token:

```sh
curl -H "Authorization: Bearer <token>" https://grafana.example.com/api/search
```

See [Service accounts](https://grafana.com/docs/grafana/v13.3/administration/service-accounts/) in the Grafana docs.

### Back up the data

Grafana keeps dashboards, users and settings in the `grafana-db` database. It keeps nothing on a volume. In the project, open the `grafana-db` database. Under **Backups**, set up S3 backups. To get a file instead, click **More** → **Export**. See [Create, back up, and restore databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/#set-up-s3-backups) and [Download a database dump](https://oss.zeabur.com/docs/zeabur/deploy/databases/#download-a-database-dump) in the Zeabur OSS docs.

## Troubleshooting

### The page shows 502 or does not load

Open the `grafana` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### The plugin catalog is empty or a plugin cannot be installed

The template turns off plugin installation, so Grafana does not download plugins. To use a plugin, build your own image that contains it and use that image for the `grafana` service.

### Grafana does not start

If you chose VictoriaMetrics or VictoriaTraces and its password is missing, the Pod shows `CreateContainerConfigError`. Open **Deployments** → **Events** to find the Secret name. For example, a store named `metrics` needs `metrics-auth` in the same project. Grafana starts automatically once the Secret has a `password` key.

### A data source cannot be reached

Grafana reaches data sources from the server, not from your browser. Use an address that the `grafana` Pod can reach, such as the cluster address of a service in the same project. See [Configure data sources](https://grafana.com/docs/grafana/v13.3/datasources/) in the Grafana docs.
