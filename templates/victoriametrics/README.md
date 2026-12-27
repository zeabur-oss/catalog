## Introduction

[VictoriaMetrics](https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/) stores metrics, the numbers that show how your apps are doing over time. It takes the same data and answers the same queries as Prometheus, and usually needs less memory and disk space.

This template runs one VictoriaMetrics for one project, managed by the VictoriaMetrics operator. Apps can send metrics to it, and it can collect them from your apps every minute. Every request needs a password. The store has no domain. It is separate from the metrics that Zeabur OSS keeps for the whole cluster.

The steps below use the name `victoriametrics`. If you entered another name in the install form, use that name in its place.

## Getting started

1. In Zeabur OSS, open the `victoriametrics` service. When **Overview** shows its replica as ready, the service is up.
2. The user name is `admin`. To get the password, open **Variables** and click the eye icon next to `httpAuth_password`. Without Zeabur OSS, read Secret `victoriametrics-auth`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret victoriametrics-auth -o jsonpath='{.data.password}' | base64 -d
   ```

3. To open its web page from your computer, forward the port with kubectl. Zeabur OSS has no screen for this:

   ```sh
   kubectl -n <namespace> port-forward service/victoriametrics 8428
   ```

   Then open `http://localhost:8428/vmui/` and sign in as `admin`. Enter `process_resident_memory_bytes` as the query and click **Execute Query**. The chart shows the memory of the store itself, so you can see that it works.
4. Collect the metrics of your app. If the app has a page with Prometheus metrics, usually `/metrics`, open the project's **Objects** page, open ConfigMap `victoriametrics-scrape`, switch to the YAML view and click **Edit**. Remove the `#` signs of the example and write the name of your app's Service and its port:

   ```yaml
   scrape_configs:
     - job_name: my-app
       static_configs:
         - targets: ["my-app:8080"]
   ```

   Review and apply. The store shows the app within about three minutes, without a restart. The query `up` then shows `1` for `my-app`. `0` means that the store cannot read the page.

Other ways to get metrics in and out are under Configuration.

## Configuration

### Send metrics from an app

Apps and agents in the same project reach the store at `http://victoriametrics:8428`, with user name `admin` and the password.

- Prometheus, Grafana Alloy and other agents write to `http://victoriametrics:8428/api/v1/write` with `remote_write` and basic auth.
- An app with an OpenTelemetry SDK needs these variables:

  ```sh
  OTEL_METRICS_EXPORTER=otlp
  OTEL_EXPORTER_OTLP_METRICS_PROTOCOL=http/protobuf
  OTEL_EXPORTER_OTLP_METRICS_ENDPOINT=http://victoriametrics:8428/opentelemetry/v1/metrics
  OTEL_EXPORTER_OTLP_METRICS_HEADERS=Authorization=Basic%20<key>
  ```

  To get `<key>`, run this with the password in place of `<password>`:

  ```sh
  printf 'admin:%s' '<password>' | base64
  ```

To try it from a terminal with `curl` in the project, send one value:

```sh
curl -u 'admin:<password>' -d 'orders_total{shop="demo"} 42' http://victoriametrics:8428/api/v1/import/prometheus
```

After about 30 seconds, the query `orders_total` shows it. See [Data ingestion](https://docs.victoriametrics.com/victoriametrics/data-ingestion/) and [OpenTelemetry](https://docs.victoriametrics.com/victoriametrics/integrations/opentelemetry/) in the VictoriaMetrics docs.

### Show the metrics in Grafana

Install the `grafana` template in the same project and enter `victoriametrics` under **VictoriaMetrics data source**. The form does not ask for the password, because Grafana reads it from the Secret. If Grafana is already installed there, add a data source of type **Prometheus** with the URL `http://victoriametrics:8428`, choose **Basic authentication**, and enter `admin` and the password. See [Grafana](https://docs.victoriametrics.com/victoriametrics/integrations/grafana/) in the VictoriaMetrics docs.

### Collect from an app that needs a password

Add `basic_auth` or `authorization` to the job in ConfigMap `victoriametrics-scrape`. People who can read the ConfigMap can read what you write there. The store has no access to the Kubernetes API, so name each target yourself. Jobs with `kubernetes_sd_configs` find nothing. See [How to scrape Prometheus exporters](https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/#how-to-scrape-prometheus-exporters-such-as-node-exporter) in the VictoriaMetrics docs.

### Keep metrics longer, or give the store more memory

The operator owns the Deployment, so change the VMSingle object. Open the project's **Objects** page, open VMSingle `victoriametrics`, switch to the YAML view and click **Edit**. Change `retentionPeriod`, or `memory` under `resources`, then review and apply. The store restarts and refuses new metrics for a short time. See [Retention](https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/#retention) in the VictoriaMetrics docs.

### What stays after you delete it

If you delete VMSingle `victoriametrics`, its volume `victoriametrics` stays in the project. Delete the PersistentVolumeClaim on the **Objects** page when you no longer need the metrics.

### Back up and restore

- `victoriametrics` — Time series on the operator-managed volume. Check its mount path in the generated Deployment.
- `victoriametrics-scrape` — ConfigMap with scrape targets.
- Secret `victoriametrics-auth` — Clients use `password` to write and query data.

Pause senders first. Ask the operator administrator to keep the store stopped during the disk copy. Copying a live index can leave it incomplete.

Check a historical sample and the scrape targets before resuming ingestion.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### A request returns 401

The user name or the password is missing or wrong. The user name is `admin`. Check the password in Secret `victoriametrics-auth`, key `password`, and look for a space or a line break at its end.

### An app does not show up after you add a target

Forward the port as in Getting started, and open `http://localhost:8428/targets`. The page lists each target with its last error. `connection refused` or `no such host` means a wrong port or Service name. If the target is not on the page, open the **Logs** tab of the `victoriametrics` service and look for an error about `scrape.yaml`. The store keeps the last valid configuration.

### The service restarts with OOMKilled

Open the `victoriametrics` service, open **Deployments** and switch to **Events**. `OOMKilled` means that the store ran out of memory. Raise `memory` as described in Configuration.
