## Introduction

[Prometheus](https://prometheus.io/docs/introduction/overview/) collects metrics, the numbers that show how your apps are doing over time. It reads them from a page of each app, usually `/metrics`, and answers queries about them.

This template runs one Prometheus for one project. You list the apps in a ConfigMap, and it collects their metrics every 30 seconds. It keeps them for 30 days. There is no sign-in and no domain, and only apps in the same project can reach it. It is separate from the metrics that Zeabur OSS keeps for the whole cluster.

To receive metrics that apps send, use the `victoriametrics` template. Prometheus only collects.

## Getting started

1. In Zeabur OSS, open the `prometheus` service. When **Overview** shows its replica as ready, the service is up. There is no password.
2. To open its web page from your computer, forward the port with kubectl. Zeabur OSS has no screen for this:

   ```sh
   kubectl -n <namespace> port-forward service/prometheus 9090
   ```

   Then open `http://localhost:9090`. Enter `up` and click **Execute**. The table shows `1` for Prometheus itself.
3. Add your app. Open the project's **Objects** page, open ConfigMap `prometheus-config`, switch to the YAML view and click **Edit**. Remove the `#` signs of the example and write the name of your app's Service and the port that serves its metrics:

   ```yaml
      - job_name: my-app
        static_configs:
          - targets: ["my-app:8080"]
   ```

   Review and apply. Prometheus reads the change without a restart, within about three minutes. Your app then appears on `http://localhost:9090/targets` with the state **UP**.

## Configuration

### Show the metrics in Grafana

Install the `grafana` template in the same project and enter `prometheus` under **Prometheus data source**. If Grafana is already installed there, add a data source of type **Prometheus** with the URL `http://prometheus:9090` and no authentication. See [Grafana support](https://prometheus.io/docs/visualization/grafana/) in the Prometheus docs.

### Collect from an app that needs a password, or from another path

Add `metrics_path`, `basic_auth` or `authorization` to the job in ConfigMap `prometheus-config`. People who can read the ConfigMap can read what you write there. Prometheus has no access to the Kubernetes API, so name each target yourself. Jobs with `kubernetes_sd_configs` find nothing. See [scrape_config](https://prometheus.io/docs/prometheus/latest/configuration/configuration/#scrape_config) in the Prometheus docs.

### Keep metrics longer

Change `time` under `retention` in ConfigMap `prometheus-config`. No restart is needed. Prometheus also deletes the oldest metrics when they use 80% of the volume. If that comes first, make the volume `prometheus-data` larger. See [Storage](https://prometheus.io/docs/prometheus/latest/storage/#operational-aspects) in the Prometheus docs.

### Send alerts

Prometheus sends alerts through an Alertmanager, which this template does not include. The simplest way is to add Prometheus to Grafana and create the alert rules there.

### Back up and restore

- Volume `prometheus-data` at `/prometheus` — Time series blocks and write-ahead log.
- `prometheus-config` — ConfigMap with scrape targets and settings.

Stop `prometheus` before copying the disk so the index and samples agree.

Check the targets and query a sample from before the backup.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### An app does not show up after you add it

Open the **Logs** tab of the `prometheus` service and look for `Error reloading config`. The line says what is wrong in the file, often the indentation. Prometheus keeps the last valid configuration. After a restart it does not start with a broken file, so correct the ConfigMap first.

### A target is DOWN

`http://localhost:9090/targets` shows the error. `connection refused` or `no such host` means a wrong port or Service name. `404` means that the metrics are on another path, so set `metrics_path`.

### Another app cannot reach Prometheus

Only Pods in the same project can connect, on port `9090`. A connection from another project or through a public domain times out. This is intended, because Prometheus has no sign-in.

### The service restarts with OOMKilled

Open the `prometheus` service, open **Deployments** and switch to **Events**. `OOMKilled` means that Prometheus ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**, or collect fewer metrics.
