## Introduction

CrowdSec reads Traefik's access logs, spots brute-force attempts and scanners, and blocks their addresses before the request reaches a service. A Traefik plugin does the blocking on the `web` and `websecure` entry points, so it covers every app behind the ingress and no app opts in.

Install it when your cluster serves the internet through Traefik. It needs Traefik and a component that provides `certificates`. Installing it also changes Traefik: it adds the plugin, which Traefik downloads from plugins.traefik.io at start, and it keeps each client's address and user agent in the access log.

The component fails open. If the CrowdSec API is unreachable, Traefik keeps serving traffic. The online API is off, so no data leaves the cluster. The keys it needs are generated for you.

CrowdSec never blocks private addresses or the shared address space `100.64.0.0/10`, which Tailscale and source NAT use. When Traefik sees a node's address instead of the visitor's, a block would stop every site behind that node.

An agent on each node reads `/var/log` through a read-only host path and runs privileged. Its client certificate can send and read alerts and delete decisions.

## Use it

CrowdSec has no Zeabur OSS screen. List what it blocks and what it saw:

```sh
kubectl -n crowdsec exec deploy/crowdsec-lapi -- cscli decisions list
kubectl -n crowdsec exec deploy/crowdsec-lapi -- cscli alerts list
```

See the [cscli decisions reference](https://doc.crowdsec.net/docs/cscli/cscli_decisions) to add or delete decisions.

### Watch before you block

Turn off **Block attackers** in the component's settings to only record attackers. Requests pass, and CrowdSec still adds its decisions. Turn it on again once the decisions hold no real visitor. Addresses that are still in the decisions are blocked at that moment.

### When a CDN or load balancer is in front

Set **Proxies in front of Traefik** in Traefik's settings first, with the addresses that your CDN or load balancer publishes. Without them, Traefik logs the proxy's address, and CrowdSec blocks the proxy with every visitor behind it. For the Traefik that K3s or RKE2 ships, see [Change settings of built-in components](https://oss.zeabur.com/docs/zeabur/cluster/components/#change-settings-of-built-in-components). CrowdSec works with one proxy in front of Traefik. With two in a row, it takes the second one for the visitor.

### Never block an address

Add your office or home to **Addresses never blocked** in the component's settings.

## Remove it

Removal deletes the agents, the local API and the bouncer middleware. The volume with the decisions stays in the `crowdsec` namespace. Check that the Traefik Pods are healthy after removal: `kubectl -n traefik get pods`. See [Remove components](https://oss.zeabur.com/docs/zeabur/cluster/components/#remove-components).

## Troubleshooting

### A real visitor is blocked

Find the address in the decisions and delete it:

```sh
kubectl -n crowdsec exec deploy/crowdsec-lapi -- cscli decisions list
kubectl -n crowdsec exec deploy/crowdsec-lapi -- cscli decisions delete --ip <address>
```

### Nothing is ever blocked

Check that the agents run and that they read Traefik's log:

```sh
kubectl -n crowdsec get pods
kubectl -n crowdsec exec ds/crowdsec-agent -- cscli metrics
```
