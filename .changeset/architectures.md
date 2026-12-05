---
default: minor
---

# Components and templates declare their CPU architectures

A component and a template have the new optional field `architectures`, a list of `amd64` and `arm64`. Without it, the component or template runs on each architecture that the catalog tests. The API publishes the field in `declaration` and `template`.

`zeabur-catalog render` checks a declared list:

- Each image that the component or template runs has a Linux image for each listed architecture in its registry.
- When the list leaves out an architecture that the catalog tests, each workload limits its pods to the listed architectures with a `nodeSelector` on `kubernetes.io/arch` or with a required node affinity on that label.

The Mattermost image has no `arm64` image, so the Mattermost template lists `architectures: [amd64]`, and its Job now selects `amd64` as its Deployment does.

The e2e tiers skip a component or template on a runner whose architecture it, or a component that it requires, does not list. `catalog list` logs each one that it leaves out, and the smoke and full tiers report it as `SKIP`.

Changes in the crates:

- `common::Architecture`, `component::Component::architectures` and `template::Template::architectures` are added.
- The problem kind `ProblemKind::Architecture` with `ArchitectureProblem` is added.
