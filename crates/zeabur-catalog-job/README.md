# zeabur-catalog-job

The program of the component Job that `zeabur-catalog-engine` plans (`job`). It takes the Job's
`Spec` as its one argument and installs each release in order with the upstream tools:

- A chart: `helm pull` with the digest check, `helm template` for the list of objects, a
  server-side apply of the chart's `crds/` as field manager `helm`, `helm upgrade --install` with
  the release's values files, then a wait until every object of `helm get manifest` is Current by
  kstatus.
- An inline release: the objects the plan wrote into its Catalog Secret, applied with
  `KUBECTL_APPLYSET=true kubectl apply --server-side --applyset=secret/applyset-<component>-<release> --prune`,
  then the wait.
- A manifest release: its files fetched with `curl` and checked against the catalog's SHA-256,
  then as an inline release.
- The `HelmChartConfig` of a chart the distribution packages, which a contributor's Job writes
  after its own releases: `kubectl apply --server-side` without an `ApplySet`.

It writes one JSON `Event` per line to stdout, the Pod log, and the `Outcome` to
`/dev/termination-log`. The image (`nix build .#catalog-job-image`) holds the program, `helm`,
`kubectl` and `curl` at the versions of `flake.lock`.
