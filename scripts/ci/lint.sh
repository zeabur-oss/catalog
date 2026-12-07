#!/usr/bin/env bash
# fmt is the formatting check that the pre-commit hook (scripts/hooks/pre-commit) also runs.
set -euo pipefail
cd "$(dirname "$0")/../.."

fmt() {
  local unformatted
  unformatted=$(gofmt -l .)
  if [[ -n "$unformatted" ]]; then
    echo "gofmt -w these files:" >&2
    echo "$unformatted" >&2
    exit 1
  fi
  cargo fmt --all --check
  nixfmt --check flake.nix
}

case "${1:-all}" in
  fmt) fmt ;;
  all)
    fmt
    shellcheck scripts/*.sh scripts/ci/*.sh scripts/hooks/pre-commit
    scripts/ci/patterns.sh
    jactionlint
    ;;
  *) echo "usage: lint.sh [fmt]" >&2; exit 2 ;;
esac
