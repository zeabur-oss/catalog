#!/usr/bin/env bash
# Publishes the component Job image of a release: each architecture's `nix build
# .#catalog-job-image` by digest, then one index of exactly those two at the tag of the release,
# all signed keyless (Sigstore, with the workflow's identity token). It prints the index by
# digest, what scripts/ci/release.sh writes into catalog.json as jobImage.
# CI only, from .github/workflows/release.yml, inside `nix develop`.
#
#   scripts/ci/release-image.sh v0.7.18 <dir with catalog-job-amd64.tar and catalog-job-arm64.tar>
set -euo pipefail

version=${1:?usage: release-image.sh <vX.Y.Z> <dir>}
dir=${2:?usage: release-image.sh <vX.Y.Z> <dir>}
: "${GITHUB_REPOSITORY:?}" "${GITHUB_ACTOR:?}" "${GH_TOKEN:?}"
owner=${GITHUB_REPOSITORY%%/*}
image="ghcr.io/${owner,,}/catalog-job"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The registry login lives in this run's own file, gone when it ends.
export DOCKER_CONFIG="$work/docker"
printf '%s' "$GH_TOKEN" | crane auth login ghcr.io --username "$GITHUB_ACTOR" --password-stdin >&2

# An image tag once published is never replaced.
if crane digest "$image:${version#v}" >/dev/null 2>&1; then
  echo "$image:${version#v} already exists; inspect it before trying again" >&2
  exit 1
fi
refs=()
for arch in amd64 arm64; do
  archive="$dir/catalog-job-$arch.tar"
  [[ -f $archive ]] || { echo "missing $archive" >&2; exit 1; }
  # The archive is a docker-archive that nix wrote as gzip; crane reads it uncompressed.
  gzip -dc "$archive" >"$work/$arch.tar" 2>/dev/null || cp "$archive" "$work/$arch.tar"
  crane push "$work/$arch.tar" "$image:${version#v}-$arch" >&2
  digest=$(crane digest "$image:${version#v}-$arch")
  cosign sign --yes "$image@$digest" >&2
  refs+=(-m "$image@$digest")
done
crane index append "${refs[@]}" -t "$image:${version#v}" >&2
index=$(crane digest "$image:${version#v}")
cosign sign --yes "$image@$index" >&2
printf '%s@%s\n' "$image" "$index"
