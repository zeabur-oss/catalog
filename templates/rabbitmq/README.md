## Introduction

[RabbitMQ](https://www.rabbitmq.com/) is a message queue. One app puts a message into a queue, and another app takes it out when it is ready. Use it for background jobs, such as sending mail, and for events between services.

This template runs one RabbitMQ node with its messages on a volume. Apps in the same project connect to port `5672`. The management page is behind your domain.

## Getting started

1. In Zeabur OSS, open the `rabbitmq` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**, for example `rabbitmq.example.com`.
2. Get the password. Open **Variables** and click the eye icon next to `RABBITMQ_DEFAULT_PASS`. Without Zeabur OSS, read Secret `rabbitmq-secrets`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret rabbitmq-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. Open the domain and sign in as `admin` with this password. The page shows your queues, connections and messages.
4. Connect an app in the same project. The URL has the user, the password, the host `rabbitmq` and the port `5672`:

   ```sh
   AMQP_URL=amqp://admin:<password>@rabbitmq:5672
   ```

   In a Kubernetes manifest, take the password from the Secret:

   ```yaml
   env:
     - name: RABBITMQ_PASSWORD
       valueFrom:
         secretKeyRef: {name: rabbitmq-secrets, key: password}
     - name: AMQP_URL
       value: amqp://admin:$(RABBITMQ_PASSWORD)@rabbitmq:5672
   ```

## Configuration

### Add a user for each app

Sign in to the management page, open **Admin** and click **Add a user**. Then click the name of the new user and set its permissions for the virtual host `/`. See [Access control](https://www.rabbitmq.com/docs/access-control).

### Change the password of admin

Change it on the management page under **Admin**. RabbitMQ reads the Secret only when it starts for the first time, so a new value in `rabbitmq-secrets` does not change the password. After you change it, update your apps.

### Keep messages over a restart

Declare the queue as durable and publish the messages as persistent. RabbitMQ then writes them to the volume. See [Queues](https://www.rabbitmq.com/docs/queues#durability).

### Back up and restore

- Volume `rabbitmq-data` at `/var/lib/rabbitmq/mnesia` — Broker state and persistent messages in durable queues.
- Secret `rabbitmq-secrets` — `password` sets the first login only. Keep the current password if it changed.

1. Pause publishers.
2. Stop consumers once they acknowledge messages in progress.
3. Stop `rabbitmq` for the disk copy. Restore with the same node name `rabbit@localhost`.

Compare a queue’s ready message count before reconnecting clients.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

### Update to a new version

Before you update to a new minor version, enable all stable feature flags under **Admin** → **Feature Flags** in the RabbitMQ management UI, because the new version doesn't start while a flag it requires is off. See [Feature Flags](https://www.rabbitmq.com/docs/feature-flags).

## Troubleshooting

### Apps can connect but cannot publish

RabbitMQ stops publishers when it uses too much memory or when its volume has less than 500 MB of free space. The **Overview** page of RabbitMQ then shows an alarm. Let consumers empty the queues, or raise **Maximum memory** under **Settings** → **Compute**. See [Memory and disk alarms](https://www.rabbitmq.com/docs/alarms).

### An app gets ACCESS_REFUSED

The user name or the password is wrong. If you changed the password on the management page, use the new one.

### The page shows 502 or does not load

Open the `rabbitmq` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
