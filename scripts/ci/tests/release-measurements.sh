#!/usr/bin/env bash
# Exercise both archive formats without a remote.
# shellcheck disable=SC2329 # The child script calls the exported commands.
set -euo pipefail
cd "$(dirname "$0")/../../.."
work=$(mktemp -d ./.test-measurements.XXXXXXXX)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/scripts/ci" "$work/source/measurements/components"
cp scripts/ci/release-measurements.sh "$work/scripts/ci/"
(
  cd "$work"
  export TMPDIR=$PWD
  echo '{}' >source/measurements/components/new.json
  gh() {
    if [[ $2 == view ]]; then
      case $failure in
        lookup) return 1 ;;
        legacy*|missing) echo false ;;
        *) echo true ;;
      esac
      return
    fi
    [[ $failure != download ]] || return 1
    while [[ $1 != --dir ]]; do shift; done
    tar -czf "$2/measurements.tar.gz" -C source measurements
    if [[ $failure == extract ]]; then echo bad >"$2/measurements.tar.gz"; fi
    (cd "$2" && sha256sum measurements.tar.gz >SHA256SUMS)
    if [[ $failure == checksum ]]; then echo bad >>"$2/measurements.tar.gz"; fi
  }
  mv() {
    if [[ $failure == publish && $1 == */measurements ]]; then return 1; fi
    command mv "$@"
  }
  git() {
    if [[ $1 == archive ]]; then
      tar -c -C source measurements
      [[ $failure != legacy-error && $failure != missing ]]
    fi
  }
  export -f gh git mv
  mkdir measurements
  echo good >measurements/old.json
  for failure in lookup missing download checksum extract legacy-error publish; do
    export failure
    tag=v0.8.0
    if [[ $failure == legacy-error ]]; then tag=v0.7.9; fi
    if scripts/ci/release-measurements.sh "$tag" >error 2>&1; then exit 1; fi
    [[ $(cat measurements/old.json) == good && ! -e measurements/components/new.json ]] ||
      { echo "lost or mixed data on $failure" >&2; exit 1; }
  done
  for failure in legacy success; do
    tag=v0.8.0
    if [[ $failure == legacy ]]; then tag=v0.7.9; fi
    echo old >measurements/old.json
    scripts/ci/release-measurements.sh "$tag"
    [[ ! -e measurements/old.json ]]
    cmp source/measurements/components/new.json measurements/components/new.json
  done
)
