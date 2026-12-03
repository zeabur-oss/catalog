---
default: minor
---

# Components declare where the objects of their CRDs belong

A new `placement` field in `component.yaml` says on which tab of a service, database or volume an object belongs, and how it names its parent: a name field, an object reference or a selector. MariaDB Operator, CloudNativePG, KEDA and K8up declare their backup and scaling kinds.
