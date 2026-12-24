## Introduction

Request metrics records, for each Service, how many requests it got, how many failed and how long they took. It reads the access log of Traefik from VictoriaLogs once a minute and writes the results to VictoriaMetrics.

Install it when you want request counts, error rates and response times without changing your apps. It needs Traefik, VictoriaLogs and VictoriaMetrics from Zeabur Catalog.

It counts the requests that reach a Service through a domain or an address that Traefik serves. It leaves out:

- Traffic between Services inside the cluster, and TCP or UDP routes.
- Requests that match no route, which Traefik answers with a 404.
- The Traefik that K3s or RKE2 installs in `kube-system`. VictoriaLogs does not collect logs there.

The series hold the namespace, the Service and the class of the status code. They hold no addresses, paths or hosts. A Service without a running replica still gets its requests counted, as `5xx`.

## Use it

Each minute shows up in VictoriaMetrics within two minutes after it ends.

| Series | Value | Labels |
| --- | --- | --- |
| `service_requests` | Requests in one minute | `namespace`, `service`, `code` (such as `2xx` or `5xx`) |
| `service_request_duration_seconds_bucket` | Requests in one minute, by how long they took | The same, and `vmrange` |
| `service_requests_counted` | `1` in each minute that was counted | `namespace` |

Each value is the total of its minute, not a counter, so add the minutes up with `sum_over_time`. Forward the port of VictoriaMetrics to query it:

```sh
kubectl -n observability port-forward svc/vmsingle-vm-victoria-metrics-k8s-stack 8428:8428
```

Requests of each Service in the last hour:

```sh
curl localhost:8428/api/v1/query --data-urlencode 'query=sum by (namespace, service) (sum_over_time(service_requests[1h]))'
```

The share of requests in `shop` that failed with a 5xx:

```sh
curl localhost:8428/api/v1/query --data-urlencode 'query=(sum(sum_over_time(service_requests{namespace="shop", code="5xx"}[1h])) default 0) / sum(sum_over_time(service_requests{namespace="shop"}[1h]))'
```

The time within which 95% of requests in `shop` finished, in seconds:

```sh
curl localhost:8428/api/v1/query --data-urlencode 'query=histogram_quantile(0.95, sum by (vmrange) (sum_over_time(service_request_duration_seconds_bucket{namespace="shop"}[1h])))'
```

A WebSocket connection counts as one request with the code `0` when it closes, and its duration is how long it stayed open. Add `code!="0"` to leave these out.

The rules count each minute once, 30 to 90 seconds after it ends. They miss log lines that reach VictoriaLogs later than that, and a minute that they could not read, such as while VictoriaLogs restarts.

A minute without requests has no `service_requests`. Use `service_requests_counted` to tell it from a minute that was not counted: every namespace has it within three minutes, also one without requests. If it has had no new value for five minutes, the counting has stopped.

## Remove it

Removal deletes the rules and the vmalert that runs them. The series already stored stay until the retention of VictoriaMetrics removes them. Traefik, VictoriaLogs and VictoriaMetrics stay. See [Remove components](https://oss.zeabur.com/docs/zeabur/cluster/components/#remove-components).

## Troubleshooting

### There are no series

Open a site of a Service, then check that the access log names the Service. If this prints nothing, Traefik comes from an older catalog release. Update it:

```sh
kubectl -n traefik logs -l app.kubernetes.io/name=traefik --tail=200 | grep KubernetesServiceName
```

Then look for errors in the log of vmalert. `connection refused` or a timeout can mean that a NetworkPolicy keeps it from VictoriaLogs. Allow Pods with the label `app.kubernetes.io/name: vmalert` in `observability` to reach port 9428:

```sh
kubectl -n observability logs deploy/vmalert-request-metrics -c vmalert --tail=20
```
