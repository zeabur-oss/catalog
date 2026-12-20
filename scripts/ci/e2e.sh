#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

# shellcheck source=scripts/ci/e2e-cluster.sh
source scripts/ci/e2e-cluster.sh

distribution=${ZEABUR_CATALOG_DISTRIBUTION:-kind}
nodes=${ZEABUR_CATALOG_NODES:-1}
case "$distribution/$nodes" in
  kind/1|kind/3|k3s/1|rke2/1|kubesolo/1) ;;
  *) echo "Unsupported cluster profile: $distribution with $nodes nodes" >&2; exit 2 ;;
esac
# ZEABUR_CATALOG_PACKAGED_TRAEFIK=true keeps the Traefik that k3s or rke2 packages.
if [[ ${ZEABUR_CATALOG_PACKAGED_TRAEFIK:-} == true && $distribution != k3s && $distribution != rke2 ]]; then
  echo "Only k3s and rke2 package Traefik" >&2
  exit 2
fi
if [[ $distribution != kind || $nodes != 1 ]]; then
  export ZEABUR_CATALOG_DISTRIBUTION="$distribution"
fi

if (( $# == 0 )); then
  echo "usage: scripts/ci/e2e.sh component::<id>|template::<id> ..." >&2
  exit 2
fi

filter=""
for test in "$@"; do
  if [[ ! $test =~ ^(component|template)::[a-z0-9]+(-[a-z0-9]+)*$ ]]; then
    echo "invalid catalog test name: $test" >&2
    exit 2
  fi
  filter+="${filter:+ | }test(=$test)"
done

if [[ -n ${ZEABUR_CATALOG_OBSERVATIONS:-} ]]; then
  mkdir -p "$ZEABUR_CATALOG_OBSERVATIONS"
  export ZEABUR_CATALOG_OBSERVATIONS
  ZEABUR_CATALOG_OBSERVATIONS=$(cd "$ZEABUR_CATALOG_OBSERVATIONS" && pwd)
fi

work=$(mktemp -d)
suffix=${work##*.}
cluster="catalog-${suffix,,}"
export KUBECONFIG="$work/kubeconfig"
host_started=false
cleanup() {
  local status=$?
  trap - EXIT
  if [[ $distribution == kind ]]; then
    echo "Deleting kind cluster $cluster"
    kind delete cluster --name "$cluster" --kubeconfig "$KUBECONFIG" || status=1
  elif [[ $host_started == true ]]; then
    reset_host "$distribution" || status=1
  fi
  rm -rf "$work"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

if [[ $distribution == kind ]]; then
  start_kind "$nodes"
else
  start_host "$distribution"
fi

# Components install through the component Job, as in Zeabur, so the cluster needs its image.
# ZEABUR_CATALOG_JOB_IMAGE_ARCHIVE names an archive already built.
archive=${ZEABUR_CATALOG_JOB_IMAGE_ARCHIVE:-$(nix build .#catalog-job-image --no-link --print-out-paths)}
gzip -dc "$archive" >"$work/catalog-job.tar"
case "$distribution" in
  kind) kind load image-archive "$work/catalog-job.tar" --name "$cluster" ;;
  k3s) sudo k3s ctr images import "$work/catalog-job.tar" ;;
  rke2)
    sudo /var/lib/rancher/rke2/bin/ctr --address /run/k3s/containerd/containerd.sock \
      --namespace k8s.io images import "$work/catalog-job.tar"
    ;;
  kubesolo) gzip -dc "$archive" | sudo /usr/local/bin/kubesolo --import-images=/var/lib/kubesolo ;;
esac
export ZEABUR_CATALOG_JOB_IMAGE=catalog-job:0.0.0

cargo_command=(cargo)
if command -v kache >/dev/null; then
  cargo_command=(kache cargo --)
fi
export ZEABUR_CATALOG_API="$work/api"
cache_args=()
if [[ -n ${ZEABUR_CATALOG_CACHE:-} ]]; then
  cache_args=(--cache "$ZEABUR_CATALOG_CACHE")
fi
"${cargo_command[@]}" run --locked -p zeabur-catalog -- api --version 0.0.0 \
  --out "$ZEABUR_CATALOG_API" "${cache_args[@]}"
if ! "${cargo_command[@]}" nextest run --locked -p zeabur-catalog-e2e --run-ignored only --no-fail-fast --success-output final -E "$filter"; then
  # The cluster as the failed trials left it.
  kubectl get helmcharts.helm.cattle.io,jobs,pods -A -o wide || true
  kubectl get events -A --sort-by=.lastTimestamp | tail -n 80 || true
  kubectl get helmcharts.helm.cattle.io,jobs -A -o yaml || true
  exit 1
fi
