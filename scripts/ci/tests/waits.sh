#!/usr/bin/env bash
# Use the Job commands from the manifests. Never connect to a service.
set -euo pipefail
cd "$(dirname "$0")/../../.."

job() {
  yq -o=json 'select(.kind == "Job") | .spec' "templates/$1/manifests.yaml" | jq -er "$2"
}

for id in coai ghost mysql metabase; do
  job "$id" '.activeDeadlineSeconds > 300 and .backoffLimit > 0 and .template.spec.restartPolicy == "OnFailure"' >/dev/null
  command=$(job "$id" '.template.spec.containers[0].command[-1]')
  if [[ $id == metabase ]]; then
    probe='curl() { return 1; }; SECONDS=300'
    target=metabase:3000/api/health
  else
    probe='mysql() { [[ $* != *SELECT* ]]; }; sleep() { exit 1; }'
    target=test-primary:3306
  fi
  if result=$(HOST=test-primary WRITABLE_PASSWORD=test APP_PASSWORD=test timeout 5 bash -euo pipefail -c "$probe
$command" 2>&1); then
    echo "$id ran setup before its service was ready" >&2
    exit 1
  fi
  [[ $result == *"timed out"*"$target"* ]] || { echo "$id: $result" >&2; exit 1; }
  if [[ $id != metabase ]]; then
    result=$(HOST=test-primary WRITABLE_PASSWORD=test APP_PASSWORD=test timeout 5 bash -ec 'mysql() { if [[ $* != *SELECT* ]]; then cat; fi; }
'"$command")
    [[ $result == *"CREATE DATABASE IF NOT EXISTS"* ]]
  fi
done

# The namespace is not ready just because the server answers.
command=$(yq -o=json '.spec.template.spec.initContainers[]? | select(.name == "default-namespace")' \
  templates/temporal/manifests.yaml | jq -er '.command[-1]')
probe='timeout() { [[ $* == *health* ]]; }'
if result=$(TEMPORAL_ADDRESS=server:7233 timeout 5 bash -c "$probe
$command" 2>&1); then exit 1; fi
[[ $result == *"default namespace"*server:7233* ]]
