# Catalog cluster tests

Each component and template installs through the catalog engine, waits until ready,
and is removed. The test checks that the cluster has only declared leftovers.
Subjects that need input values, setup objects or functional checks define them in
`src/components` or `src/templates`.

On a Linux machine or VM with Docker, run
`nix develop -c scripts/ci/e2e.sh component::<id>` to test one component in a
disposable cluster.
