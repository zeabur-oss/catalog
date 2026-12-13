#!/usr/bin/env bash
# Refresh only the components changed on this Renovate branch. A force-push
# can replace the entire branch, so compare with its fork point, not HEAD^.
set -euo pipefail
cd "$(dirname "$0")/../.."
paths=$(git diff --name-only --diff-filter=AM --no-renames --merge-base "${1:-origin/main}" -- 'components/*/component.yaml')
ids=()
while IFS= read -r path; do
  if [[ $path =~ ^components/([a-z0-9-]+)/component\.yaml$ ]]; then
    ids+=("${BASH_REMATCH[1]}")
  fi
done <<<"$paths"
if (( ${#ids[@]} == 0 )); then exit 0; fi
scripts/update-charts-hash.sh "${ids[@]}" >&2
for id in "${ids[@]}"; do
  file=nix/charts/$id.hash
  if ! git ls-files --error-unmatch "$file" &>/dev/null || ! git diff --quiet -- "$file"; then
    jq -cn --arg id "$id" --arg hash "$(cat "$file")" '{id: $id, hash: $hash}'
  fi
done | jq -sc 'if length > 0 then . else empty end'
