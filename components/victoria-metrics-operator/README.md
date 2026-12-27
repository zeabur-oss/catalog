## Introduction

The VictoriaMetrics operator creates and manages the metrics and log stores from custom resources such as `VMSingle` and `VLSingle`. It also reads Prometheus operator objects, so existing app manifests keep working.

You do not install it on its own. VictoriaMetrics and VictoriaLogs need it, and Zeabur OSS installs it first. It needs cert-manager (or another component that provides `certificates`), which issues the certificate for its admission webhook.

It manages its objects in every namespace. It can read every Secret, create Pods in any namespace and create ClusterRoles and bindings, so treat its token as cluster-admin.

## Use it

The operator has no Zeabur OSS screen. It starts to work when you install VictoriaMetrics or VictoriaLogs. Check that it runs and list what it manages:

```sh
kubectl -n observability get deploy victoria-metrics-operator
kubectl get vmsingle,vlsingle -A
```

To write your own objects, such as scrape targets and alert rules, see the [operator documentation](https://docs.victoriametrics.com/operator/).

## Remove it

Remove the VictoriaMetrics and VictoriaLogs components first, and keep a copy of any alert rules or notification channels you want to reuse. Then list the stores that are left in other projects:

```sh
kubectl get vmsingle,vmcluster,vlsingle,vlcluster,vtsingle,vtcluster -A
```

Before the operator goes, a cleanup Job deletes its objects in the `observability` Namespace. This includes stores, agents, alert rules, scrape objects, probes and the notification channels stored as `VMAlertmanagerConfig`. Objects in other Namespaces are left alone.

Catalog blocks removal when it finds a store in another namespace. If you uninstall the chart directly, those stores lose their controller. Their namespaces can get stuck in `Terminating`. Reinstall the operator to let it finish pending deletions.

The CRDs stay, and so does the cleanup hook's ClusterRole and ClusterRoleBinding. Zeabur OSS refuses to remove it while another installed component needs it. See [Remove components](https://oss.zeabur.com/docs/zeabur/cluster/components/#remove-components). The cleanup Job and its ServiceAccount also use the hook policy `before-hook-creation`. Check for them in `observability` after removal.

## Troubleshooting

### Creating a VictoriaMetrics object fails with a webhook error

The admission webhook needs its certificate. Check that it is ready and that the operator Pod runs:

```sh
kubectl -n observability get certificate victoria-metrics-operator-validation
kubectl -n observability get pods
```
