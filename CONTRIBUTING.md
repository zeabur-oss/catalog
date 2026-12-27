# Contributing

Thanks for helping. The [documentation](docs/index.mdx) explains the data format and how to add a
component or a template; this file covers the process.

## Developer Certificate of Origin

This project uses the [Developer Certificate of Origin](https://developercertificate.org/)
(DCO) instead of a CLA. Every commit must carry a `Signed-off-by` line with the
author's name and email, which you add with `git commit -s`:

```text
Signed-off-by: Your Name <you@example.com>
```

By signing off you certify the DCO 1.1 for that commit. CI rejects pull
requests with commits that are not signed off by their author. To fix an
existing branch: `git rebase --signoff main`, then force-push.

## Pull requests

- One component or template per pull request when you can; CI tests each in
  isolation.
- Explain why the catalog offers a component in a comment at the top of its file,
  and why each value is set in a comment next to it. Its `metadata.summary` says
  what it gives the cluster in one plain sentence, in English, zh-TW and zh-CN.
- Use `catalog.zeabur.com/v4` and `/v4/`. Components and templates share top-level `inputs` and `groups`. A component patch names a `release`. A template patch names only its object in `target`. Render checks read exceptions from `config/lint.yaml`, which stays out of the API. For Helm, keep the entire outer list when changing an element. Reuse existing Secret keys and generated values.

- A template meets the [template standards](docs/reference/template-standards.mdx).
- Never copy secrets, account IDs, domains, IP addresses or cloud-specific
  settings into values. When a default test needs more, add a Rust fixture under
  `crates/zeabur-catalog-e2e/src/components/` or `src/templates/`.
- Run `cargo run -p zeabur-catalog -- check` and `cargo run -p zeabur-catalog -- render`
  before pushing (inside `nix develop`). The render also runs the template lint;
  `render <id>` renders one component or template.
- When you change `versions` in `config/kubernetes.yaml`, run `nix build .#kubernetes-schemas`
  and set `hash` of `kubernetes-schemas` in `flake.nix` to the hash that Nix prints.

## When tests run

- **Every pull request (`check`, about 5 minutes):** Rust formatting and tests, schema and license
  checks, rendering, the template lint, and a dry run of every manifest
  against a real API server. Nothing is installed.
- **The merge queue (`smoke`).** Rust tests install, check and remove changed
  components and templates, and subjects that install a changed component. Changes
  to shared code or CI configuration add the representative tests in
  `zeabur-catalog e2e-list`. Changes to `config/kubernetes.yaml` test the whole catalog.
- **Before a release (`full`):** what is stale, on one and three nodes,
  amd64 and arm64, with idle memory and CPU, uninstall and leftover checks. A component
  or template is stale when the latest release has no passing run of its current inputs
  on a node count and architecture: its file, the files of what it installs first, and
  the Kubernetes or distribution release in `config/kubernetes.yaml`. What installs it
  runs too. `zeabur-catalog e2e-list --tier full --measurements measurements` prints that list, with the
  latest release's `measurements/` in the checkout ([Releases](#releases)).

Run `check` with `nix develop -c scripts/ci/check.sh`. On a Linux machine or VM with
Docker, run `nix develop -c scripts/ci/e2e.sh component::<id>` or use `template::<id>`.
Run the same trial with idle measurements by setting `ZEABUR_CATALOG_DISTRIBUTION=kind`.
Set `ZEABUR_CATALOG_NODES=3` for a three-node cluster and `ZEABUR_CATALOG_OBSERVATIONS`
to save the result.

## Releases

1. A push to `main` runs `.github/workflows/release-pr.yml`. When a released file differs from the
   latest release tag's, the bot opens or refreshes the version pull request, `release/next`,
   which changes `Cargo.toml` and `Cargo.lock` and lists the commits since that tag. The files that
   only this repository uses (`.github/`, `scripts/`, `CONTRIBUTING.md` and `renovate.json`) start
   no release. Review the list and the dependency table, and merge after the required checks pass.
   The change list and version update use one checkout of `main`. Catalog has no
   changesets.
2. The merge runs `.github/workflows/release.yml`. It runs `full` (`.github/workflows/e2e.yml`) on
   what is stale against the latest release's measurements. No other push to `main` starts these
   tests. When a job fails, it releases nothing and opens or updates the issue "The release failed"
   with the failed jobs and the run.
3. It merges the new measurements with the latest release's
   (`zeabur-catalog measurements merge --into measurements`), and zeabur-oss-bot tags the tested
   commit of `main` with the merged workspace version.
4. The tag runs the workflow again. It builds `bundle.tar.gz`, `api-v<N>.tar.gz` and
   `measurements.tar.gz`, the merged measurements, with `scripts/ci/release.sh` and only signed
   Nix caches, signs and attests `SHA256SUMS` with `zeabur-oss-release` of
   [zeabur-oss/.github](https://github.com/zeabur-oss/.github), publishes the release with notes
   from the titles of the merged pull requests, and publishes its API under `/v<N>/`.

A pull request title is a line of the release notes: write it for the users of the catalog. When
users must act to upgrade, such as after an upgrade that the API server refuses, mark a commit and
the title as a breaking change (`feat(format)!:`, or a `BREAKING CHANGE:` footer in the commit) and
say how to migrate in the pull request body.

- **A retry.** When the tests of a merged version fail, merge the fix or the revert, then run
  `gh workflow run release.yml --ref main`. It tests the HEAD of `main` and releases it as that
  version. Nothing retries by itself, and there is no next version pull request until the version
  has its tag.
- **A minor release.** Run `gh workflow run release-pr.yml -f version=v0.8.0`, then merge the version
  pull request. Later pushes keep the version in the proposed `Cargo.toml`. It must be after the latest tag.
- **A rollback.** Run the Release workflow on the release tag to publish its API again:
  `gh workflow run release.yml --ref vX.Y.Z`. A tag before v0.7.1 has no such
  workflow; run its `pages.yml` instead: `gh workflow run pages --ref vX.Y.Z`.
- **Stale on a laptop.** `zeabur-catalog e2e-list --tier full` compares with `measurements/` in the checkout,
  which Git ignores. Extract the latest release's `measurements.tar.gz` there first:

  ```sh
  scripts/ci/release-measurements.sh "$(gh release view --repo zeabur-oss/catalog --json tagName --jq .tagName)"
  ```

## License

By contributing you agree that your contributions are licensed under the
Apache License 2.0.
