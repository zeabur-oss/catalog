#!/usr/bin/env bash
# Run fetch in a catalog of one component. Both the Nix builder and the hash
# updater start in an empty scratch directory with absolute input/output paths.
set -euo pipefail
mkdir "$2"
mkdir -p components/item
cp "$1" components/item/component.yaml
zeabur-catalog fetch --cache "$2"
# Helm's index and repository configuration are not part of the pinned inputs.
rm -rf "$2/helm"
