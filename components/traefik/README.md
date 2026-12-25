## Introduction

Traefik Proxy receives requests from the internet and sends them to your services by domain. Zeabur OSS public domains, redirects and passwords use it, and cert-manager needs an ingress component in the cluster.

It serves Kubernetes Ingress objects and Gateway API routes (GatewayClass `traefik`), and it reads Traefik objects such as Middleware. Its IngressClass is the cluster default. Its Service keeps client addresses (`externalTrafficPolicy: Local`), so only nodes that run Traefik receive traffic.

The component turns some things off. The dashboard is off. The chart creates no Gateway. Traefik objects cannot reference objects in other namespaces. The JSON access log keeps a short list of fields and never logs headers or query strings.

Traefik reads Services, Secrets and routes in every namespace, and writes the status of routes.

K3s and RKE2 ship their own Traefik. Zeabur OSS shows it as installed by the distribution. To change its settings, see [Change settings of built-in components](https://oss.zeabur.com/docs/zeabur/cluster/components/#change-settings-of-built-in-components).

## Use it

In Zeabur OSS, add a public domain on the service's **Networking** tab. Zeabur OSS creates the Ingress or route for you. See [Add public domains and HTTPS](https://oss.zeabur.com/docs/zeabur/configure/domains/).

On a cluster with 2 or more nodes, set `deployment.kind` to `DaemonSet`, so that Traefik runs on every node. With `externalTrafficPolicy: Local`, only nodes that run Traefik serve traffic. On a single node, keep the default `Deployment`, and use `deployment.replicas` to set its Pods.

## Remove it

Removing Traefik stops all ingress. Ingress, HTTPRoute and Middleware objects stay, but nothing serves them, and the CRDs stay. cert-manager needs an ingress component, so Zeabur OSS refuses to remove Traefik while cert-manager is installed. Check that no public domain still needs it. See [Remove components](https://oss.zeabur.com/docs/zeabur/cluster/components/#remove-components).

## Troubleshooting

### No domain answers

Run `kubectl -n traefik get pods` and `kubectl -n traefik get service traefik`. The Service needs an external address from the load balancer, and a Traefik pod must run on a node that receives traffic.

### The GatewayClass is not accepted

Run `kubectl describe gatewayclass traefik` and read the condition's reason.

### A large upload ends with 502

Traefik ends a request that takes longer than its read timeout, body included. The component sets it to 1 hour. The Traefik that K3s and RKE2 ship keeps Traefik's own limit of 60 seconds. On K3s, add these values to its `HelmChartConfig`. On RKE2, the name is `rke2-traefik`.

```yaml
apiVersion: helm.cattle.io/v1
kind: HelmChartConfig
metadata:
  name: traefik
  namespace: kube-system
spec:
  valuesContent: |-
    ports:
      web:
        transport:
          respondingTimeouts:
            readTimeout: 1h
      websecure:
        transport:
          respondingTimeouts:
            readTimeout: 1h
```
