#!/usr/bin/env bash
# Pass component IDs to refresh just those caches. With no arguments refresh all.
set -euo pipefail
cd "$(dirname "$0")/.."
if (( $# == 0 )); then
  for file in components/*/component.yaml; do
    id=${file#components/}
    set -- "$@" "${id%/*}"
  done
fi
for id in "$@"; do
  if [[ ! $id =~ ^[a-z0-9][-a-z0-9]*$ || ! -f components/$id/component.yaml ]]; then
    echo "Unknown component: $id" >&2
    exit 1
  fi
done

root=$PWD
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
tool=$(nix build .#zeabur-catalog --no-link --print-out-paths)
export PATH="$tool/bin:$PATH"
for id in "$@"; do
  mkdir "$tmp/$id"
  (cd "$tmp/$id" && bash "$root/scripts/fetch-component.sh" "$root/components/$id/component.yaml" "$PWD/cache")
  nix hash path "$tmp/$id/cache" >"$tmp/$id.hash"
done
# Do not change any hashes if one of the downloads failed.
mkdir -p nix/charts
for id in "$@"; do
  file=nix/charts/$id.hash
  if ! cmp -s "$tmp/$id.hash" "$file"; then
    cp "$tmp/$id.hash" "$file"
    echo "$file: $(cat "$file")"
  fi
done
