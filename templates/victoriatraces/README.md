## Introduction

[VictoriaTraces](https://docs.victoriametrics.com/victoriatraces/) stores traces. A trace shows the path of one request through your apps, and how long each step took.

This template runs one VictoriaTraces for one project, managed by the VictoriaMetrics operator, and keeps traces for 14 days. Your apps send traces to it with OpenTelemetry, and you look at them in Grafana. Every request needs a password. The store has no domain.

The steps below use the name `victoriatraces`. If you entered another name in the install form, use that name in its place.

## Getting started

1. In Zeabur OSS, open the `victoriatraces` service. When **Overview** shows its replica as ready, the service is up.
2. The user name is `admin`. To get the password, open **Variables** and click the eye icon next to `httpAuth_password`. Without Zeabur OSS, read Secret `victoriatraces-auth`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret victoriatraces-auth -o jsonpath='{.data.password}' | base64 -d
   ```

3. Send the traces of an app in the same project. The app needs an OpenTelemetry SDK or agent. First make the key, with the password in place of `<password>`:

   ```sh
   printf 'admin:%s' '<password>' | base64
   ```

   Then add these variables to the app under **Variables**, with the name of your app in place of `my-app` and the key in place of `<key>`:

   ```sh
   OTEL_SERVICE_NAME=my-app
   OTEL_TRACES_EXPORTER=otlp
   OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=http/protobuf
   OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://victoriatraces:10428/insert/opentelemetry/v1/traces
   OTEL_EXPORTER_OTLP_TRACES_HEADERS=Authorization=Basic%20<key>
   ```

   These variables affect only traces. Logs and metrics can go to another place.
4. Use the app once, then check that a trace arrived. Forward the port with kubectl. Zeabur OSS has no screen for this:

   ```sh
   kubectl -n <namespace> port-forward service/victoriatraces 10428
   ```

   Then open `http://localhost:10428/select/vmui/`, sign in as `admin` and run the query `{resource_attr:service.name="my-app"}`. After a few seconds it lists the spans of your app, which are the single steps of the traces.
5. Look at the traces in Grafana. Install the `grafana` template in the same project and enter `victoriatraces` under **VictoriaTraces data source**. The form does not ask for the password, because Grafana reads it from the Secret. If Grafana is already installed, open **Connections** → **Data sources** there and add **Jaeger** with the URL `http://victoriatraces:10428/select/jaeger`, **Basic authentication**, `admin` and the password. Then open **Explore** and select your app under **Service Name**.

## Configuration

### An app that can only use gRPC

This store takes traces over HTTP only. Its gRPC port cannot ask for a password, so it is closed. Set the protocol of the app to `http/protobuf`, or put an OpenTelemetry Collector in between. See [Data ingestion](https://docs.victoriametrics.com/victoriatraces/data-ingestion/) in the VictoriaTraces docs.

### Keep traces longer, or give the store more memory

The operator owns the Deployment, so change the VTSingle object. Open the project's **Objects** page, open VTSingle `victoriatraces`, switch to the YAML view and click **Edit**. Change `retentionPeriod`, or `memory` under `resources`, then review and apply. The store restarts and refuses new traces for a short time. See [Retention](https://docs.victoriametrics.com/victoriatraces/#retention) in the VictoriaTraces docs.

### What stays after you delete it

If you delete VTSingle `victoriatraces`, its volume `victoriatraces` stays in the project. Delete the PersistentVolumeClaim on the **Objects** page when you no longer need the traces.

### Back up and restore

- `victoriatraces` — Trace data on the operator-managed volume. Check its mount path in the generated Deployment.
- Secret `victoriatraces-auth` — Clients use `password` to write and query data.

Pause senders first. Ask the operator administrator to keep the store stopped during the disk copy. Copying a live index can leave it incomplete.

Check an old trace by ID before resuming ingestion.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### A request returns 401

The user name or the password is missing or wrong. The user name is `admin`. Check the password in Secret `victoriatraces-auth`, key `password`, and look for a space or a line break at its end. If you use `<key>`, make it again.

### No traces of an app arrive

Look at the logs of the app for an error about `victoriatraces`. Check that the app is in the same project, that the protocol is `http/protobuf`, and that the endpoint ends with `/insert/opentelemetry/v1/traces`.

### The service restarts with OOMKilled

Open the `victoriatraces` service, open **Deployments** and switch to **Events**. `OOMKilled` means that the store ran out of memory. Raise `memory` as described in Configuration, or let your apps send fewer traces, for example one in ten with `OTEL_TRACES_SAMPLER=parentbased_traceidratio` and `OTEL_TRACES_SAMPLER_ARG=0.1`.
