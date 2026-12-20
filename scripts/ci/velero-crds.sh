#!/usr/bin/env bash
# Run after render. With no flag, audit the current pair even on main.
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
component=components/velero/component.yaml

compare() {
  jq -nc --slurpfile retained "$1" --slurpfile chart "$2" -f scripts/ci/velero-crds.jq
}

# Synthetic reinstall: a release was removed but its CLI-managed Restore
# survived. The same v1 name does not imply the same OpenAPI schema.
jq -n '{kind:"CustomResourceDefinition",metadata:{name:"restores.velero.io"},
  spec:{group:"velero.io",versions:[{name:"v1",served:true,storage:true,
  schema:{openAPIV3Schema:{properties:{spec:{properties:{resourcePolicy:{type:"object"}}}}}}}]}}' > "$work/old"
jq 'del(.spec.versions[0].schema.openAPIV3Schema.properties.spec.properties.resourcePolicy)' \
  "$work/old" > "$work/stale"
[[ $(compare "$work/old" "$work/old") == '[]' ]]
[[ $(compare "$work/old" "$work/stale") == '["restores.velero.io"]' ]]

pins() {
  yq -o=json -I=0 '.releases[] | select(.name == "velero") |
    [.repo, .chart, .version, .chartDigest, .values.image, .values.upgradeCRDs]' "$1" | jq -ceS .
}

# The chart can lag the server (12.2.x ships 1.18 CRDs with a 1.19 server).
# A pin change then gets a warning for the manual review; the audit fails.
mode=${1:-}
if [[ $mode == --changed ]]; then
  base=$(git merge-base HEAD "${CATALOG_BASE:-origin/main}")
  git show "$base:$component" > "$work/base"
  previous=$(pins "$work/base")
  current=$(pins "$component")
  if [[ $previous == "$current" ]]; then
    echo "Velero pins unchanged; synthetic reinstall checks passed"
    exit 0
  fi
fi

# Velero embeds these bases in its CLI. Read the source as data only.
tag=$(yq -e '.releases[] | select(.name == "velero") | .values.image.tag' "$component")
tag=${tag%%@*}
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Unsupported Velero tag: $tag" >&2; exit 1; }
curl -fsSL --retry 3 "https://codeload.github.com/velero-io/velero/tar.gz/refs/tags/$tag" \
  -o "$work/source.tgz"
tar -xzf "$work/source.tgz" -C "$work" "velero-${tag#v}/config/crd"
yq -o=json -I=0 '.' "$work/velero-${tag#v}"/config/crd/*/bases/velero.io_*.yaml > "$work/cli"
for file in out/render/*/components/velero/velero.yaml; do
  yq -o=json -I=0 'select(.kind == "CustomResourceDefinition")' "$file" > "$work/chart"
  conflicts=$(compare "$work/cli" "$work/chart")
  if [[ $conflicts != '[]' ]]; then
    message="$file: bundled CRDs differ from Velero $tag spec.versions: $conflicts"
    message+=". Check reinstall with retained CRDs before changing the chart or server."
    if [[ $mode == --changed ]]; then
      echo "::warning file=$component::$message"
    else
      echo "$message" >&2
      exit 1
    fi
  fi
done
