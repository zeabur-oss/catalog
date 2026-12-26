---
name: zeabur-catalog-dev
description: Development loop for the Zeabur Catalog repository — the checks CI runs, the cluster test tiers, and the rules for value comments and for manifests at scale. Use before changing any component, template, Rust, Nix or CI file in this repo.
---

# Zeabur Catalog development loop

Data format and how to add a component or template: `docs/contribute/add-component.mdx`, `docs/contribute/add-template.mdx`. Template rules:
`docs/reference/template-standards.mdx`. Pull request rules: `CONTRIBUTING.md`.

Use `catalog.zeabur.com/v4` and `/v4/`. Components and templates share top-level `inputs` and `groups`. A component patch names a `release`. A template patch names only its object in `target`. Render checks read exceptions from `config/lint.yaml`, which stays out of the API. For Helm, keep the entire outer list when changing an element. Reuse existing Secret keys and generated values.

## Checks (what CI runs)
Each pull request job is `nix develop -c scripts/ci/<job>.sh` (the jobs of `.github/workflows/ci.yml`).
The Release workflow builds its files with `scripts/ci/release.sh <version> <dir>`. Underneath:
```sh
nix develop -c cargo run -p zeabur-catalog -- check  # schema, licences, references, value comments, template rules
nix develop -c cargo run -p zeabur-catalog -- schema # writes schema/v4 from the Rust types; edit those, not the output
nix build .#api  # the static API into result/v4, checked against the schemas
nix build .#charts  # read chartDigest and urlDigests for offline rendering
nix develop -c cargo run -p zeabur-catalog -- render  # helm template every profile, the template lint, kubeconform
nix develop -c cargo run -p zeabur-catalog -- render <id>  # one component, or one template with its e2e values and what it installs
```
`crates/zeabur-catalog-format` is the typed model and the installer rules in Rust, and
`crates/zeabur-catalog-engine` decides what an install does from them (today, template rendering);
the `rust` job runs `scripts/ci/rust.sh` (rustfmt, `cargo lint`, docs, nextest with every
`conformance/select/` and `conformance/template/` case, the check that `schema/v4` matches the Rust types, cargo-deny). Iterate with `nix develop -c cargo nextest run -p zeabur-catalog-format`.
Cluster tests run on a disposable Linux machine or VM with Docker. The pull request check
uses its own local API server and needs no Docker.

```sh
nix develop -c scripts/ci/check.sh
nix develop -c scripts/ci/e2e.sh component::<id>
nix develop -c scripts/ci/e2e.sh template::<id>
ZEABUR_CATALOG_DISTRIBUTION=kind nix develop -c scripts/ci/e2e.sh component::<id>
```

The default Rust test installs, waits and removes the subject. For test values, prerequisites
or functional checks, add `crates/zeabur-catalog-e2e/src/components/<id>.rs` or
`crates/zeabur-catalog-e2e/src/templates/<id>.rs` and register the file in the corresponding module.

`zeabur-catalog e2e-list --since <commit>` prints the merge queue matrix. It selects changed
subjects and subjects that install a changed component. Changes to shared Rust or CI files
add representative tests. A change to `config/kubernetes.yaml` selects every test. For the full-tier matrix, use
`zeabur-catalog e2e-list --tier full --measurements measurements`, after
`scripts/ci/release-measurements.sh <tag>` writes the release's `measurements/`. Use
`--distributions kind,k3s` to limit the matrix. To save observations, set
`ZEABUR_CATALOG_OBSERVATIONS` when running the trials. Merge them with
`zeabur-catalog measurements merge --into measurements <observation-dir>`.

## Values and manifests

- A value comment states the constraint or the difference from the upstream default, not the
  history or the measurements behind it.
- One operator per cluster reconciles every instance of its kind. Never ship a controller,
  Deployment or CronJob per tenant item.
- A CronJob can run zero or two times, so its Job is idempotent. Keep finished Jobs bounded:
  `successfulJobsHistoryLimit: 3`, `failedJobsHistoryLimit: 1`, `ttlSecondsAfterFinished`.
- A workload that keeps required state in memory or on its own volume runs one replica, unless a
  shared store lets it run more.
- A value that ends up in one object stays under the object size limits.
