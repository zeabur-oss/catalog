#!/usr/bin/env bash
# Writes the hash of `nix build .#charts`, the charts and manifests the components pin, to
# nix/charts.hash. Run it after a change of a chart, a chartDigest, a URL or a urlDigest.
#
#   scripts/update-charts-hash.sh
set -euo pipefail
cd "$(dirname "$0")/.."

# With no hash, nix fetches the charts again and prints the hash it got. A failure keeps the old one.
old=$(cat nix/charts.hash)
trap 'echo "$old" >nix/charts.hash' ERR
: >nix/charts.hash
log=$(nix build .#charts --no-link 2>&1) || true
if ! [[ $log =~ got:[[:space:]]*(sha256-[A-Za-z0-9+/=]+) ]]; then
  echo "$log" >&2
  echo "$old" >nix/charts.hash
  exit 1
fi
got=${BASH_REMATCH[1]}
echo "$got" >nix/charts.hash
nix build .#charts --no-link
echo "nix/charts.hash: $got"
