---
default: minor
---

# A template's services come from its manifests

`template.yaml` no longer has `services`. The catalog reads them from `manifests.yaml`: each Deployment, StatefulSet and operator database is a service, its ports are the named ports of the Services that select its pods, its resources are the sum of its containers, in whole bytes or millicores when the schema does not take the text as written, its domains are the hosts of the Ingresses and HTTPRoutes that reach it, and its `podSecurity` is the most restrictive level its pods pass. `templates/<id>.json` publishes `services` in the same shape as before.

A service that runs at `baseline` is named in the new field `security.baseline`. The template lint refuses manifests that it cannot read as services: a Service that selects no workload, a Service port without a name or that reaches no container port, a host that reaches no service, and two services with the same name.
