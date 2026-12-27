## Introduction

[Loki](https://grafana.com/docs/loki/latest/get-started/overview/) stores logs and searches them. Unlike the log view of a single app, it keeps the logs of many apps in one place, and they stay after an app restarts.

This template runs one Loki for one project, with a volume and 30 days of logs. Your apps send their logs to it, and you read them in Grafana. Loki has no web page, no sign-in and no domain. Only apps in the same project can reach it.

Loki does not collect what your apps print. An app must send its logs, for example with OpenTelemetry.

## Getting started

1. In Zeabur OSS, open the `loki` service. When **Overview** shows its replica as ready, the service is up. This takes about half a minute. There is no password.
2. Send the logs of an app in the same project. An app with an OpenTelemetry SDK needs these variables. Add them to the app under **Variables**, with the name of your app in place of `my-app`:

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_LOGS_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_LOGS_ENDPOINT=http://loki:3100/otlp/v1/logs
   ```

   These variables affect only logs. Traces and metrics can go to another place.
3. Check that the logs arrive. Forward the port with kubectl. Zeabur OSS has no screen for this:

   ```sh
   kubectl -n <namespace> port-forward service/loki 3100
   ```

   In another terminal, list the apps that sent logs:

   ```sh
   curl http://localhost:3100/loki/api/v1/label/service_name/values
   ```

   The answer names your app, such as `"data":["my-app"]`.
4. Read the logs in Grafana. Install the `grafana` template in the same project and enter `loki` under **Loki data source**. If Grafana is already installed, open **Connections** → **Data sources** there and add **Loki** with the URL `http://loki:3100` and no authentication. Then open **Explore** and enter this query:

   ```logql
   {service_name="my-app"}
   ```

## Configuration

### Send logs without OpenTelemetry

Logging libraries and agents with Loki support use this address, with no user name:

```text
http://loki:3100/loki/api/v1/push
```

To try it from a terminal with `curl` in the project, send one line:

```sh
curl -H 'Content-Type: application/json' http://loki:3100/loki/api/v1/push \
  -d "{\"streams\":[{\"stream\":{\"app\":\"demo\"},\"values\":[[\"$(date +%s)000000000\",\"hello\"]]}]}"
```

The query `{app="demo"}` then shows it. See [Send data to Loki](https://grafana.com/docs/loki/latest/send-data/) in the Loki docs.

### Keep logs longer

Open **Variables** of the `loki` service and change `LOKI_RETENTION`, for example to `60d`. The service restarts. If the logs need more space, make the volume `loki-data` larger. See [Log retention](https://grafana.com/docs/loki/latest/operations/storage/retention/) in the Loki docs.

### Change other settings

The configuration file is in ConfigMap `loki-config`. Loki reads it only at start. Open the project's **Objects** page, open the ConfigMap, switch to the YAML view, click **Edit**, change it, then review and apply. Then click **Restart** at the top of the `loki` service page. See [Loki configuration parameters](https://grafana.com/docs/loki/latest/configure/) in the Loki docs.

### Back up and restore

- Volume `loki-data` at `/loki` — Log chunks and their index.

Pause log senders and stop `loki`. A live copy can leave the index out of sync with the chunks.

Query a familiar label and time range and compare a saved log line.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### No logs of an app arrive

Look at the logs of the app itself for an error about `loki`. Check that the app is in the same project and that the port is `3100`. A connection from another project or through a public domain times out. This is intended, because Loki has no sign-in.

### Loki refuses logs with status 400

The answer gives the reason. `timestamp too old` or `entry too far behind` means that the app sends old log lines, or that its clock is wrong.

### The service restarts with OOMKilled

Open the `loki` service, open **Deployments** and switch to **Events**. `OOMKilled` means that Loki ran out of memory, often in a query over a long time. Raise **Maximum memory** under **Settings** → **Compute**, or query a shorter time.
