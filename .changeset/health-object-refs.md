---
default: minor
---

# Health checks name objects as Kubernetes does and wait for kstatus

A health check's `resource` is `{apiVersion, kind, namespace, name}` or `{apiVersion, kind, namespace, selector}`, where `selector` is a Kubernetes label selector with `matchLabels` and `matchExpressions`. Any `apiVersion` and `kind` is allowed. `all: true` is removed: an empty `selector: {}` selects every object of the kind, as in Kubernetes.

The objects are ready when kstatus finds them `Current`. `condition` replaces the kstatus result for a kind that kstatus cannot judge, because kstatus finds an object with none of the conditions it knows `Current`. The schema requires `condition` for an `APIService` and a `GatewayClass`. `zeabur-catalog check` refuses `condition` for a `Deployment`, `DaemonSet`, `StatefulSet`, `Pod` and `Job`, a missing `namespace` for a namespaced built-in kind, and a `namespace` for a cluster-scoped kind. `zeabur-catalog render` compares the `namespace` of a custom resource with the scope of its CRD in the render.

Traefik's `controller` check waits for its Pods by kstatus, without `condition: Ready`.

Changes in the crates:

- `component::HealthKind` is removed. `HealthResource` has `api_version`, `kind`, `namespace`, `name` and `selector`, and the methods `group` and `version`. `component::LabelSelector`, `LabelSelectorRequirement` and `SelectorOperator` are added; `LabelSelector::query` writes a selector as `kubectl -l` reads it.
- `progress::health_resource` takes the check's `HealthResource` and finds the served resource of its `apiVersion` and `kind`. `progress::check_progress` uses kstatus without a `condition` and only the condition with one. `progress::selector` is removed.
- The problems `ConditionJudged`, `HealthWithoutNamespace` and `HealthClusterScoped` are added.
