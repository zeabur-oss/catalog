# zeabur-catalog-job

The program of the component Job that `zeabur-catalog-engine` plans (`job`). It takes the Job's
`Spec` as its one argument and installs each release in order with the upstream tools:

- A chart: `helm pull` with the digest check, `helm template` for the list of objects, a
  server-side apply of the chart's `crds/` as field manager `helm`, `helm upgrade --install` with
  the release's values files, then a wait until every object of `helm get manifest` is Current by
  kstatus.
  Each upgrade has the description `zeabur-catalog-job`, which Helm keeps per revision.
- A change made with `helm upgrade`, such as `-f values.yaml` or `--reuse-values --set x=y`, is a
  supported way to change a chart release's values. When someone else deployed the release's
  current revision, the Job compares its values with those of the Job's last revision and merges
  each path that was added or changed into the release's Overrides Secret,
  `<component>-<release>-overrides` with the key `values.yaml`, as field manager
  `zeabur-catalog-job`, before `helm template`. Both `helm template` and `helm upgrade` read
  that file, and the Job says which paths it kept. A key removed by hand, or set to null, is not
  kept. A release with no revision of the Job keeps nothing.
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
