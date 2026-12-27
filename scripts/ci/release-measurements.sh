#!/usr/bin/env bash
# Replaces measurements/ with the measurements of the release <tag>: its measurements.tar.gz,
# checked against its SHA256SUMS. A release up to v0.7.9 has no measurements.tar.gz and keeps them
# in the commit of its tag.
#
#   scripts/ci/release-measurements.sh <tag>
set -euo pipefail
cd "$(dirname "$0")/../.."
tag=${1:?usage: scripts/ci/release-measurements.sh <tag>}
repo=zeabur-oss/catalog

dir=$(mktemp -d ./.measurements.XXXXXXXX)
cleanup() {
  local status=$?
  if [[ -d $dir/previous && ! -e measurements ]]; then
    mv "$dir/previous" measurements || return 1
  fi
  rm -rf "$dir"
  if ((status != 0)); then echo "Could not load measurements for $tag. Retry with the same tag." >&2; fi
}
trap cleanup EXIT
has=$(gh release view "$tag" --repo "$repo" --json assets \
  --jq 'any(.assets[]; .name == "measurements.tar.gz")')
if [[ $has == true ]]; then
  gh release download "$tag" --repo "$repo" --dir "$dir" \
    --pattern measurements.tar.gz --pattern SHA256SUMS
  (cd "$dir" && sha256sum --check --ignore-missing --quiet SHA256SUMS)
  tar -xzf "$dir/measurements.tar.gz" -C "$dir" --no-same-owner measurements
else
  git fetch --quiet --depth=1 "https://github.com/$repo.git" "refs/tags/$tag"
  git archive FETCH_HEAD measurements | tar -x -C "$dir"
fi

if [[ -z $(find "$dir/measurements" -type f -name '*.json' -size +0c -print -quit) ]]; then
  echo "$tag has no measurement files" >&2
  exit 1
fi
if [[ -d measurements ]]; then mv measurements "$dir/previous"; fi
mv "$dir/measurements" measurements
echo "measurements/ of $tag: $(find measurements -name '*.json' | wc -l | tr -d ' ') files"
