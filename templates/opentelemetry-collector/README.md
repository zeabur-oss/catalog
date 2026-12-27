## Introduction

The [OpenTelemetry Collector](https://opentelemetry.io/docs/collector/) gives the apps of a project one address for their traces, metrics and logs. It passes the data on to the stores you choose, so the apps need no store addresses or passwords.

This template runs the contrib edition of the collector. It fits the templates VictoriaMetrics, VictoriaLogs, VictoriaTraces, Loki and Tempo: enter their service names in the install form. Without a store, the collector only writes to its log how much data arrives.

## Getting started

1. In Zeabur OSS, open the `opentelemetry-collector` service. When **Overview** shows its replica as ready, the collector is up.
2. Send the data of an app in the same project. The app needs an OpenTelemetry SDK or agent. Add these variables to the app under **Variables**, with the name of your app in place of `my-app`:

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_EXPORTER_OTLP_ENDPOINT=http://opentelemetry-collector:4318
   OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf
   OTEL_TRACES_EXPORTER=otlp
   OTEL_METRICS_EXPORTER=otlp
   OTEL_LOGS_EXPORTER=otlp
   ```

   Set an exporter to `none` for data you do not want. For gRPC, use port `4317` and the protocol `grpc`.
3. Use the app once, then open the **Logs** tab of the `opentelemetry-collector` service. Lines with `Traces`, `Metrics` or `Logs` show how much arrived.
4. Look at the data in your store, for example in Grafana. The `grafana` template can connect to the same stores from its install form.

## Configuration

### Add or change a store

The connections are in ConfigMap `opentelemetry-collector-config`, one file for each store. Open the project's **Objects** page, open the ConfigMap, switch to the YAML view and click **Edit**. For example, this sends traces to the `tempo` service:

```yaml
  tempo.yaml: |
    exporters:
      otlp_http/tempo:
        endpoint: http://tempo:4318
        sending_queue: {batch: {}}
    service:
      pipelines:
        traces/tempo: {receivers: [otlp], processors: [memory_limiter], exporters: [otlp_http/tempo]}
```

To remove a store, set its file to `"{}"`. Review and apply, then click **Restart** at the top of the service page.

### Send data to another service

Put any other [exporter](https://opentelemetry.io/docs/collector/components/exporter/) into `custom.yaml` in the same ConfigMap, with a pipeline of its own as in the example above. Keep keys out of the ConfigMap: add them under **Variables** and write `${env:MY_KEY}` in the file.

### Metrics and Prometheus

The `prometheus` template collects metrics from apps itself and does not take data from the collector. To send metrics through the collector, use the `victoriametrics` template.

## Troubleshooting

### The app reports that it cannot reach the collector

Check that the app is in the same project. A connection from another project or through a public domain times out. This is intended, because the collector has no sign-in. Port `4318` needs the protocol `http/protobuf`, and port `4317` needs `grpc`.

### The collector does not start

If you chose VictoriaMetrics, VictoriaLogs or VictoriaTraces and its password is missing, the Pod shows `CreateContainerConfigError`. Open **Deployments** → **Events** to see which Secret is missing the `password` key or has not been created yet. For example, a store named `logs` needs `logs-auth` in the same project. The collector starts automatically when the password is available.

### Data arrives in the collector but not in the store

Open the **Logs** tab and look for `Exporting failed`. The line names the store. `lookup` in the error means that the service name is wrong.

### The service restarts with OOMKilled

Open **Deployments** and switch to **Events**. `OOMKilled` means that the collector ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**.

See [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
