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

rm -rf measurements
has=$(gh release view "$tag" --repo "$repo" --json assets \
  --jq 'any(.assets[]; .name == "measurements.tar.gz")')
if [[ $has == true ]]; then
  dir=$(mktemp -d)
  trap 'rm -r "$dir"' EXIT
  gh release download "$tag" --repo "$repo" --dir "$dir" \
    --pattern measurements.tar.gz --pattern SHA256SUMS
  (cd "$dir" && sha256sum --check --ignore-missing --quiet SHA256SUMS)
  tar -xzf "$dir/measurements.tar.gz" --no-same-owner measurements
else
  git fetch --quiet --depth=1 "https://github.com/$repo.git" "refs/tags/$tag"
  git archive FETCH_HEAD measurements | tar -x
fi
echo "measurements/ of $tag: $(find measurements -name '*.json' | wc -l | tr -d ' ') files"
