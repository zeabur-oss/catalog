---
default: minor
---

# Components have no profiles and no defaults

A component's Helm release now has one set of `values`. The `single-node` values of each release are now in its `values`. The `multi-node` values are removed. Zeabur proposes replicas and other sizing for a cluster with more nodes; the catalog does not guess them.

`defaults` is removed. The catalog no longer says which components a fresh cluster starts with: Zeabur decides what to preselect.

Changes in the API and the crate:

- `Index.profiles`, `Profile`, `PerProfile`, `Mode`, `Component::mode` and `values::profile_values` are removed. `release_values` takes no profile.
- A render is one object, `{kubernetesVersion, workloads, persistentVolumeClaims}`, not one object per profile.
- A measurement environment has `nodes` (1 or 3) in place of `profile`.
- `select::Config` has no `profile`, and `installOrder` of a candidate is one list. The left-out reason `unsupported` is removed.
- The problems `optInRecommended` and `profileSwitch` are removed. `upgrade`, `requires` and `installOrder` have no profile.
- In the install order, a capability with several providers resolves to the first by id. `select` picks a tested provider first, then the first by id.
- `zeabur-catalog render` writes `out/<version>/components/<id>/<release>.yaml`.
- A licence that is not OSI-approved is allowed only when it is in `optInOnly`. Such a component is never installed unless a person picks it.
