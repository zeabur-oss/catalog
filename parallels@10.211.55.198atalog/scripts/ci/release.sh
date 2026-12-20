#!/usr/bin/env bash
# The files of a release: bundle.tar.gz from `nix build .#release`, api-v<N>.tar.gz, the static
# API of major N from `nix build .#api`, the build that Zeabur reads too, and measurements.tar.gz,
# the measurements/ that the API holds. A release builds on the commit of its tag with the merged
# measurements in measurements/, so its files are reproducible from that commit and its
# measurements.tar.gz (scripts/ci/release-measurements.sh <version>).
# CI builds them at version 0.0.0 with no measurements, so a Cargo.lock change that breaks the
# nix build fails here first. A change inside v<N> keeps every file passing the schemas of the
# latest published release's api-v<N>.tar.gz and of each release in config/readers.txt, which
# released Zeabur reads the API with; a breaking change goes to v<N+1>, which has none yet.
#
# A release names the image of the component Job that the release workflow published,
# $JOB_IMAGE (image@sha256:<digest>), in catalog.json. CI builds that image instead.
#
#   scripts/ci/release.sh [<version> <dir>]
set -euo pipefail
cd "$(dirname "$0")/../.."

published=$(mktemp -d)
if [[ $# == 0 ]]; then
  trap 'rm -r "$published"' EXIT
  out=${CI_ARTIFACTS:-$PWD/out/ci}
  rm -rf "$out"
else
  out=${2:?usage: scripts/ci/release.sh [<version> <dir>]}
  [[ -d measurements ]] || { echo "no measurements/ to release" >&2; exit 1; }
  # Nix builds from the files that git tracks: stage the version that .#api names and the
  # measurements it publishes, for this build only.
  [[ ${JOB_IMAGE:-} =~ ^[^@[:space:]]+@sha256:[0-9a-f]{64}$ ]] ||
    { echo "JOB_IMAGE is not an image by digest: ${JOB_IMAGE:-}" >&2; exit 1; }
  printf '%s\n' "${1#v}" >VERSION
  printf '%s\n' "$JOB_IMAGE" >JOB_IMAGE
  git add --force VERSION JOB_IMAGE measurements
  trap 'rm -r "$published"; git rm -rq --cached VERSION JOB_IMAGE measurements; rm VERSION JOB_IMAGE' EXIT
fi
mkdir -p "$out"
dir=$(cd "$out" && pwd)

# Without arguments this is the CI release job, and the check job of the same workflow runs
# scripts/ci/check.sh. A tagged release runs the checks here.
if [[ $# != 0 ]]; then
  cargo run --locked -p zeabur-catalog -- check
  cargo run --locked -p zeabur-catalog -- render
fi
nix build .#release
if [[ $# == 0 ]]; then
  nix build .#catalog-job-image --no-link
fi
install -m 644 result/bundle.tar.gz "$dir/bundle.tar.gz"
# The bundle is the test kit only; readers take components, templates and measurements from the API.
kit='^(crosscheck\.json|conformance/.*|schema/v3/(select|template)-case\.schema\.json|LICENSE|README\.md)$'
extra=0
while read -r entry; do
  if [[ ! $entry =~ $kit ]]; then
    echo "bundle.tar.gz holds $entry, outside the test kit; the API publishes catalog data" >&2
    extra=1
  fi
done < <(tar -tzf "$dir/bundle.tar.gz")
if ((extra)); then exit 1; fi

api=$(nix build .#api --no-link --print-out-paths)
major=$(ls "$api")
[[ "$major" =~ ^v[0-9]+$ ]] || { echo "zeabur-catalog api wrote $major, not one v<N> directory" >&2; exit 1; }
tar -C "$api" --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner --mode=u+w,go-w,a+rX \
  -c "$major" | gzip -9n >"$dir/api-$major.tar.gz"
if [[ $# != 0 ]]; then
  tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner --mode=u+w,go-w,a+rX \
    -c measurements | gzip -9n >"$dir/measurements.tar.gz"
fi

# The latest release, and every release a released Zeabur still reads the API with.
readers=()
while read -r tag _; do
  [[ -z $tag || $tag == \#* ]] || readers+=("$tag")
done <config/readers.txt
for tag in latest "${readers[@]}"; do
  if [[ $tag == latest ]]; then
    url="https://github.com/zeabur-oss/catalog/releases/latest/download/api-$major.tar.gz"
  else
    url="https://github.com/zeabur-oss/catalog/releases/download/$tag/api-$major.tar.gz"
  fi
  rm -rf "${published:?}/$major" "$published/api.tar.gz"
  status=$(curl -sSL -o "$published/api.tar.gz" -w '%{http_code}' "$url")
  case $status in
    200)
      tar -xzf "$published/api.tar.gz" -C "$published"
      echo "compat with the $tag release's api-$major"
      cargo run --locked -q -p zeabur-catalog -- compat "$published/$major" "$api/$major"
      ;;
    404) echo "the $tag release has no api-$major.tar.gz; nothing to compare" ;;
    *) echo "downloading the $tag release's api-$major.tar.gz: HTTP $status" >&2; exit 1 ;;
  esac
done
