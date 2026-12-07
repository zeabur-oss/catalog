#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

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

work=$(mktemp -d)
suffix=${work##*.}
cluster="catalog-${suffix,,}"
export KUBECONFIG="$work/kubeconfig"
cleanup() {
  local status=$?
  trap - EXIT
  echo "Deleting kind cluster $cluster"
  if ! kind delete cluster --name "$cluster" --kubeconfig "$KUBECONFIG" && (( status == 0 )); then
    status=1
  fi
  rm -rf "$work"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

config="$work/kind.yaml"
cat > "$config" <<'YAML'
apiVersion: kind.x-k8s.io/v1alpha4
kind: Cluster
nodes:
  - role: control-plane
YAML

if [[ -n ${ZEABUR_REGISTRY_MIRRORS:-} ]]; then
  IFS=, read -ra mirrors <<< "$ZEABUR_REGISTRY_MIRRORS"
  for entry in "${mirrors[@]}"; do
    entry="${entry#"${entry%%[![:space:]]*}"}"
    entry="${entry%"${entry##*[![:space:]]}"}"
    registry=${entry%%=*}
    endpoint=${entry#*=}
    if [[ $entry != *=* || ! $registry =~ ^[a-zA-Z0-9][a-zA-Z0-9.:-]*$ || -z $endpoint ]]; then
      echo "ZEABUR_REGISTRY_MIRRORS expects registry=endpoint" >&2
      exit 2
    fi
    mkdir -p "$work/certs.d/$registry"
    endpoint_toml=$(jq -n --arg endpoint "$endpoint" '$endpoint')
    printf 'server = "https://%s"\n\n[host.%s]\n  capabilities = ["pull", "resolve"]\n' \
      "$registry" "$endpoint_toml" > "$work/certs.d/$registry/hosts.toml"
  done
  cat >> "$config" <<YAML
    extraMounts:
      - hostPath: $work/certs.d
        containerPath: /etc/containerd/certs.d
        readOnly: true
containerdConfigPatches:
  - |
    [plugins."io.containerd.grpc.v1.cri".registry]
      config_path = "/etc/containerd/certs.d"
YAML
fi

pins=config/kubernetes.yaml
kind create cluster --name "$cluster" --image "kindest/node:$(yq -r '.e2e.version' "$pins")" \
  --kubeconfig "$KUBECONFIG" --config "$config" --wait 5m

controller_version=$(yq -r '.helmController.version' "$pins")
controller_sha=$(yq -r '.helmController.sha256' "$pins")
curl -fsSL --retry 4 -o "$work/helm-controller.yaml" \
  "https://github.com/k3s-io/helm-controller/releases/download/$controller_version/deploy-cluster-scoped.yaml"
printf '%s  %s\n' "$controller_sha" "$work/helm-controller.yaml" | sha256sum --check
kubectl apply --server-side -f "$work/helm-controller.yaml"
kubectl -n helm-controller rollout status deployment/helm-controller --timeout=5m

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
"${cargo_command[@]}" nextest run --locked -p zeabur-catalog-e2e --run-ignored only --no-fail-fast --success-output final -E "$filter"
