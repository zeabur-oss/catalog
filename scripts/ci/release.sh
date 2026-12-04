#!/usr/bin/env bash
# The files of a release: bundle.tar.gz from `nix build .#release`, and api-v<N>.tar.gz, the static
# API of major N. `zeabur-catalog api` renders charts that helm fetches, so the API is built outside the
# nix sandbox. Both are reproducible: the Release workflow verifies a draft by building them again.
# CI builds them at flake.nix's version, so a Cargo.lock change that breaks the nix build fails
# here first. A change inside v<N> keeps every file passing the schemas of the latest published
# release's api-v<N>.tar.gz and of each release in config/readers.txt, which released Zeabur
# reads the API with; a breaking change goes to v<N+1>, which has none yet.
#
#   scripts/ci/release.sh [<version> <dir>]
set -euo pipefail
cd "$(dirname "$0")/../.."

version=${1:-v$(nix eval --raw .#zeabur-catalog.version)}
if [[ $# == 0 ]]; then
  out=${CI_ARTIFACTS:-$PWD/out/ci}
  rm -rf "$out"
else
  out=${2:?usage: scripts/ci/release.sh [<version> <dir>]}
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
install -m 644 result/bundle.tar.gz "$dir/bundle.tar.gz"

api=$(mktemp -d)
published=$(mktemp -d)
trap 'rm -r "$api" "$published"' EXIT
cargo run --locked -q -p zeabur-catalog -- api --version "${version#v}" --out "$api"
major=$(ls "$api")
[[ "$major" =~ ^v[0-9]+$ ]] || { echo "zeabur-catalog api wrote $major, not one v<N> directory" >&2; exit 1; }
tar -C "$api" --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner --mode=u+w,go-w,a+rX \
  -c "$major" | gzip -9n >"$dir/api-$major.tar.gz"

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
