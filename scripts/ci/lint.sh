#!/usr/bin/env bash
# fmt is the formatting check that the pre-commit hook (scripts/hooks/pre-commit) also runs.
set -euo pipefail
cd "$(dirname "$0")/../.."

fmt() {
  if command -v kache >/dev/null; then
    kache cargo -- fmt --all --check
  else
    cargo fmt --all --check
  fi
  nixfmt --check flake.nix nix/charts.nix
}

case "${1:-all}" in
  fmt) fmt ;;
  all)
    fmt
    if [[ -e go.mod || -e go.sum || -e tools || -e config/e2e.yaml ]]; then
      echo "Remove the retired catalog tools and their test configuration." >&2
      exit 1
    fi
    shopt -s nullglob
    shellcheck -x scripts/*.sh scripts/ci/*.sh scripts/ci/tests/*.sh scripts/hooks/pre-commit
    for test in scripts/ci/tests/*.sh; do bash "$test"; done
    scripts/ci/patterns.sh
    jactionlint
    ;;
  *) echo "usage: lint.sh [fmt]" >&2; exit 2 ;;
esac
