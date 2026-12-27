#!/usr/bin/env bash
# Test the workflow steps with a local history and a proposal whose title was edited.
# shellcheck disable=SC2329 # Each step runs in a child shell.
set -euo pipefail
cd "$(dirname "$0")/../../.."
workflow=.github/workflows/release-pr.yml
plan=$(yq '.jobs.plan.steps[] | select(.id == "plan") | .run' "$workflow")
# shellcheck disable=SC2016 # Replace the Linux path in the step text.
plan=${plan//'$(< /proc/sys/kernel/random/uuid)'/delimiter}
GITHUB_OUTPUT=$(mktemp ./.test-plan.XXXXXXXX)
export GITHUB_OUTPUT
trap 'rm -f "$GITHUB_OUTPUT"' EXIT

gh() {
  case $1 in
    api) echo "false proposed chore(release): v0.9.2" ;;
    release) echo v0.8.0 ;;
    run) echo "Release main $tested" ;;
    *) return 1 ;;
  esac
}
git() {
  case "$*" in
    'tag --list') echo v0.8.0 ;;
    'rev-parse HEAD') echo planned ;;
    'show proposed:Cargo.toml'|'show HEAD:Cargo.toml') printf '[workspace.package]\nversion = "0.9.0"\n' ;;
    'show planned:Cargo.toml') printf '[workspace.package]\nversion = "0.8.0"\n' ;;
    "log --format=- %s v0.8.0..planned "*) echo '- update @types/bun' ;;
    'fetch --quiet --force origin refs/tags/v0.8.0:refs/tags/v0.8.0') ;;
    'rev-parse refs/tags/v0.8.0^{commit}') echo "$tagged" ;;
    'tag --list --format=%(contents) v0.8.0') echo 'Measurements: run 42' ;;
    *) echo "unexpected git call: $*" >&2; return 1 ;;
  esac
}
export -f gh git
notice=$(REQUESTED='' bash -eo pipefail -c "$plan")
[[ $notice == *"::warning::"* ]]
rg -qx 'version=v0.9.0' "$GITHUB_OUTPUT"
rg -qx 'revision=planned' "$GITHUB_OUTPUT"
rg -qF -- '- update @<!-- -->types/bun' "$GITHUB_OUTPUT"
: >"$GITHUB_OUTPUT"
REQUESTED=v1.0.0 bash -eo pipefail -c "$plan"
rg -qx 'version=v1.0.0' "$GITHUB_OUTPUT"
# shellcheck disable=SC2016 # Compare the Actions expression as text.
yq -e '.concurrency.queue == "max" and .jobs.open.steps[0].with.ref == "${{ needs.plan.outputs.revision }}"' "$workflow" >/dev/null

workflow=.github/workflows/release.yml
plan=$(yq '.jobs.plan.steps[] | select(.id == "plan") | .run' "$workflow")
export GITHUB_REPOSITORY=local/catalog
for event in push workflow_dispatch; do
  : >"$GITHUB_OUTPUT"
  GITHUB_EVENT_NAME=$event BEFORE=planned bash -eo pipefail -c "$plan"
  rg -qxF 'version=v0.9.0' "$GITHUB_OUTPUT"
  rg -qxF 'published=v0.8.0' "$GITHUB_OUTPUT"
  rg -qxF 'release=true' "$GITHUB_OUTPUT"
done

verify=$(yq '.jobs.build.steps[] | select(.id == "tested") | .run' "$workflow")
export VERSION=v0.8.0 tagged=planned tested=planned
bash -eo pipefail -c "$verify"
rg -qxF 'run=42' "$GITHUB_OUTPUT"
if tagged=moved bash -eo pipefail -c "$verify" >/dev/null; then exit 1; fi
if tested=other bash -eo pipefail -c "$verify" >/dev/null; then exit 1; fi
