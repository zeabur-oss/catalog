#!/usr/bin/env bash
# Checks each hash in config/kubernetes.yaml against the version next to it. Renovate moves a
# version but not its hashes, so a stale hash otherwise shows only when e2e downloads the file.
# A release asset is compared with the digest GitHub keeps for it, with no download. A file in
# the repository at the tag has no such digest, so it is downloaded and hashed.
# Needs GH_TOKEN (or a gh login) for the GitHub API.
set -euo pipefail
cd "$(dirname "$0")/../.."

config=config/kubernetes.yaml
failed=0
checked=0
download=$(mktemp)
trap 'rm -f "$download"' EXIT

pinned() { yq -e "$1" "$config"; }

compare() { # <what> <pinned> <found>
  checked=$((checked + 1))
  if [[ -z $3 ]]; then
    echo "$config: $1: not found" >&2
    failed=1
  elif [[ $2 != "$3" ]]; then
    echo "$config: $1: pinned $2, the release has $3" >&2
    failed=1
  else
    echo "$1: $2"
  fi
}

asset() { # <repo> <tag> <asset name> <yq path of its hash>
  local found
  found=$(gh api "repos/$1/releases/tags/${2//+/%2B}" \
    --jq ".assets[] | select(.name == \"$3\") | .digest | ltrimstr(\"sha256:\")")
  compare "$1 $2 $3" "$(pinned "$4")" "$found"
}

file() { # <repo> <tag> <path in the repository> <yq path of its hash>
  local found _
  local url="https://raw.githubusercontent.com/$1/${2//+/%2B}/$3"
  curl -fsSL --connect-timeout 15 --max-time 120 --retry 7 --retry-max-time 150 -o "$download" "$url" || {
    echo "Could not download $url (120 s per attempt). Check connectivity and retry with the same pins." >&2
    return 1
  }
  read -r found _ < <(sha256sum "$download")
  compare "$1 $2 $3" "$(pinned "$4")" "$found"
}

# The files e2e downloads (scripts/ci/e2e-cluster.sh).
k3s=$(pinned .k3s.version)
asset k3s-io/k3s "$k3s" k3s .k3s.sha256.amd64
asset k3s-io/k3s "$k3s" k3s-arm64 .k3s.sha256.arm64
file k3s-io/k3s "$k3s" install.sh .k3s.installScript

rke2=$(pinned .rke2.version)
asset rancher/rke2 "$rke2" rke2.linux-amd64.tar.gz .rke2.sha256.amd64
asset rancher/rke2 "$rke2" rke2.linux-arm64.tar.gz .rke2.sha256.arm64
file rancher/local-path-provisioner "$(pinned .rke2.localPath.version)" deploy/local-path-storage.yaml .rke2.localPath.sha256

kubesolo=$(pinned .kubesolo.version)
asset portainer/kubesolo "$kubesolo" "kubesolo-$kubesolo-linux-amd64.tar.gz" .kubesolo.sha256.amd64
asset portainer/kubesolo "$kubesolo" "kubesolo-$kubesolo-linux-arm64.tar.gz" .kubesolo.sha256.arm64
asset k3s-io/helm-controller "$(pinned .helmController.version)" deploy-cluster-scoped.yaml .helmController.sha256

# A hash this script does not check would go stale unseen.
total=$(yq '[.. | select(tag == "!!str" and test("^[0-9a-f]{64}$"))] | length' "$config")
if [[ $total != "$checked" ]]; then
  echo "$config has $total hashes and scripts/ci/pins.sh checks $checked: add the new one there" >&2
  failed=1
fi

exit "$failed"
