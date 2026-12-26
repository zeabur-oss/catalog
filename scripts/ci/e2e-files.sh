#!/usr/bin/env bash
# Keeps the small files that every cluster of the full tests needs, so that the test jobs, some
# hundred of them, don't each ask GitHub for the same file. The binaries stay with their jobs.
set -euo pipefail
cd "$(dirname "$0")/../.."

# shellcheck source=scripts/ci/e2e-cluster.sh
source scripts/ci/e2e-cluster.sh

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$kept"
for file in helm_controller_manifest k3s_install_script local_path_manifest; do
  "$file" "$work/$file"
  read -r sha _ < <(sha256sum "$work/$file")
  mv "$work/$file" "$kept/$sha"
done
