## Introduction

[VictoriaLogs](https://docs.victoriametrics.com/victorialogs/) stores logs and searches them. It has a web page where you can look through the logs of many apps in one place.

This template runs one VictoriaLogs for one project, managed by the VictoriaMetrics operator, and keeps logs for 30 days. It does not collect what apps print by itself: your apps, or a log agent, send their logs to it. Every request needs a password. The store has no domain.

The steps below use the name `victorialogs`. If you entered another name in the install form, use that name in its place.

## Getting started

1. In Zeabur OSS, open the `victorialogs` service. When **Overview** shows its replica as ready, the service is up.
2. The user name is `admin`. To get the password, open **Variables** and click the eye icon next to `httpAuth_password`. Without Zeabur OSS, read Secret `victorialogs-auth`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret victorialogs-auth -o jsonpath='{.data.password}' | base64 -d
   ```

3. Send the logs of an app in the same project. The app needs an OpenTelemetry SDK or agent. First make the key, with the password in place of `<password>`:

   ```sh
   printf 'admin:%s' '<password>' | base64
   ```

   Then add these variables to the app under **Variables**, with the name of your app in place of `my-app` and the key in place of `<key>`:

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_LOGS_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_LOGS_ENDPOINT=http://victorialogs:9428/insert/opentelemetry/v1/logs
   OTEL_EXPORTER_OTLP_LOGS_HEADERS=Authorization=Basic%20<key>
   ```

   These variables affect only logs. Traces and metrics can go to another place.
4. Look at the logs. Forward the port with kubectl. Zeabur OSS has no screen for this:

   ```sh
   kubectl -n <namespace> port-forward service/victorialogs 9428
   ```

   Then open `http://localhost:9428/select/vmui/`, sign in as `admin` and run the query `*`. It shows all logs of the last minutes. `{service.name="my-app"}` shows only the logs of your app.

## Configuration

### Send logs in another way

Apps and agents in the same project reach the store at `http://victorialogs:9428`, with user name `admin` and the password.

- Grafana Alloy, Promtail and other Loki clients write to `http://victorialogs:9428/insert/loki/api/v1/push` with basic auth.
- Anything that can send HTTP can send JSON lines. To try it, run this from a terminal with `curl` in the project. The time `0` means now:

  ```sh
  curl -u 'admin:<password>' -H 'Content-Type: application/stream+json' \
    -d '{"app":"demo","message":"hello","time":"0"}' \
    'http://victorialogs:9428/insert/jsonline?_stream_fields=app&_msg_field=message&_time_field=time'
  ```

  The query `{app="demo"}` then shows the line.

See [Data ingestion](https://docs.victoriametrics.com/victorialogs/data-ingestion/) in the VictoriaLogs docs for Fluent Bit, Vector and others.

### Search the logs

Queries use LogsQL. `error` finds the word in all logs, `{app="demo"} error` only in one app, and `_time:1h error` only in the last hour. See [LogsQL](https://docs.victoriametrics.com/victorialogs/logsql/) in the VictoriaLogs docs.

The `grafana` template cannot show these logs, because that needs an extra Grafana plugin. If you want to read logs in Grafana, use the `loki` template.

### Keep logs longer, or give the store more memory

The operator owns the Deployment, so change the VLSingle object. Open the project's **Objects** page, open VLSingle `victorialogs`, switch to the YAML view and click **Edit**. Change `retentionPeriod`, or `memory` under `resources`, then review and apply. The store restarts and refuses new logs for a short time. See [Retention](https://docs.victoriametrics.com/victorialogs/#retention) in the VictoriaLogs docs.

### What stays after you delete it

If you delete VLSingle `victorialogs`, its volume `victorialogs` stays in the project. Delete the PersistentVolumeClaim on the **Objects** page when you no longer need the logs.

### Back up and restore

- `victorialogs` — Log entries on the operator-managed volume. Check its mount path in the generated Deployment.
- Secret `victorialogs-auth` — Clients use `password` to write and query data.

Pause senders first. Ask the operator administrator to keep the store stopped during the disk copy. Copying a live index can leave it incomplete.

Check a log entry in a known time range before resuming ingestion.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### A request returns 401

The user name or the password is missing or wrong. The user name is `admin`. Check the password in Secret `victorialogs-auth`, key `password`, and look for a space or a line break at its end. If you use `<key>`, make it again.

### No logs of an app arrive

Look at the logs of the app for an error about `victorialogs`. Check that the app is in the same project and that the endpoint ends with `/insert/opentelemetry/v1/logs`. The store drops lines that are older than the retention time or more than two days in the future.

### The service restarts with OOMKilled

Open the `victorialogs` service, open **Deployments** and switch to **Events**. `OOMKilled` means that the store ran out of memory. Raise `memory` as described in Configuration.
