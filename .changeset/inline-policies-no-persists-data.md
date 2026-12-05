---
default: minor
---

# Network policies are an inline release; persistsData and smoke leave the published format

`networkPolicies` is removed. A component puts the NetworkPolicy objects that admit the traffic it needs from elsewhere in an ordinary `inline` release, listed first in `releases`. Metrics Server and Zeabur Builder now have a `network-policies` release with the same objects as before. An installer applies it as it applies any release.

`persistsData` is removed. Nothing read it.

`smoke` leaves `component.yaml` and `template.yaml`. It is test data, so it moves to `components/<id>/e2e.yaml` and `templates/<id>/e2e.yaml`, which the API does not publish. A smoke check keeps its shape. `zeabur-catalog check` reads these files strictly and fails on a template without a smoke check.

Changes in the crates:

- `Component::persists_data`, `Component::network_policies` and `Component::smoke` are removed, with `component::Smoke` and `component::Wait`.
- `Template::smoke` is removed, with `template::Smoke`, `template::HttpCheck` and `template::SqlCheck`.
- The problems `NetworkPolicies` and `NetworkPolicy` are removed. `TemplateProblem::WithoutSmoke` is added.
