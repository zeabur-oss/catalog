## Introduction

[Tempo](https://grafana.com/docs/tempo/latest/introduction/) stores traces. A trace shows the path of one request through your apps, and how long each step took.

This template runs one Tempo for one project, with a volume and 14 days of traces. Your apps send traces to it with OpenTelemetry, and you look at them in Grafana. Tempo has no web page, no sign-in and no domain. Only apps in the same project can reach it.

## Getting started

1. In Zeabur OSS, open the `tempo` service. When **Overview** shows its replica as ready, the service is up. There is no password.
2. Send the traces of an app in the same project. The app needs an OpenTelemetry SDK or agent. Add these variables to the app under **Variables**, with the name of your app in place of `my-app`:

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_TRACES_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://tempo:4318/v1/traces
   ```

   These variables affect only traces. Logs and metrics can go to another place.
3. Use the app once, then check that a trace arrived. Forward the port with kubectl. Zeabur OSS has no screen for this:

   ```sh
   kubectl -n <namespace> port-forward service/tempo 3200
   ```

   In another terminal, list the latest traces:

   ```sh
   curl http://localhost:3200/api/search
   ```

   The answer names your app in `rootServiceName`. A new trace can take half a minute to appear. The list covers only the last minutes.
4. Look at the traces in Grafana. Install the `grafana` template in the same project and enter `tempo` under **Tempo data source**. If Grafana is already installed, open **Connections** → **Data sources** there and add **Tempo** with the URL `http://tempo:3200` and no authentication. Then open **Explore**, choose **Search** and select your app under **Service Name**.

## Configuration

### Send traces over gRPC

Some apps and agents send OTLP over gRPC. Use port `4317` and no path:

```sh
OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=grpc
OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://tempo:4317
```

This template accepts only OTLP. An app that sends Zipkin or Jaeger data needs an OpenTelemetry Collector in between. See [Instrument for distributed tracing](https://grafana.com/docs/tempo/latest/set-up-for-tracing/instrument-send/) in the Tempo docs.

### Keep traces longer

Open **Variables** of the `tempo` service and change `TEMPO_RETENTION`, for example to `30d`. The service restarts. If the traces need more space, make the volume `tempo-data` larger.

### Change other settings

The configuration file is in ConfigMap `tempo-config`. Tempo reads it only at start. Open the project's **Objects** page, open the ConfigMap, switch to the YAML view, click **Edit**, change it, then review and apply. Then click **Restart** at the top of the `tempo` service page. See [Configuration](https://grafana.com/docs/tempo/latest/configuration/) in the Tempo docs.

### Back up and restore

- Volume `tempo-data` at `/var/tempo` — Trace blocks and write-ahead log.

Pause trace senders before stopping `tempo`.

Look up an old trace ID and compare its spans.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### No traces of an app arrive

Look at the logs of the app for an error about `tempo`. Port `4318` needs the protocol `http/protobuf` and the path `/v1/traces`. Port `4317` needs `grpc` and no path. Check that the app is in the same project. A connection from another project or through a public domain times out. This is intended, because Tempo has no sign-in.

### The service restarts with OOMKilled

Open the `tempo` service, open **Deployments** and switch to **Events**. `OOMKilled` means that Tempo ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**, or let your apps send fewer traces, for example one in ten with `OTEL_TRACES_SAMPLER=parentbased_traceidratio` and `OTEL_TRACES_SAMPLER_ARG=0.1`.
