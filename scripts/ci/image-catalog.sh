#!/usr/bin/env bash
# Moves the images of the PostgreSQL ClusterImageCatalog in components/cloudnative-pg to those of
# CloudNativePG's own standard-trixie catalog, for the majors the component already lists. The
# upstream catalog has no releases and its tags carry a build date, so Renovate does not track it.
set -euo pipefail
cd "$(dirname "$0")/../.."

file=components/cloudnative-pg/component.yaml
url=https://raw.githubusercontent.com/cloudnative-pg/artifacts/main/image-catalogs/catalog-standard-trixie.yaml
catalog='.releases[] | select(.name == "image-catalog") | .manifests | from_yaml | .spec.images[]'
shape='^ghcr\.io/cloudnative-pg/postgresql:[0-9][0-9.]*-[0-9]{12}-standard-trixie@sha256:[a-f0-9]{64}$'

upstream=$(curl --fail --silent --show-error --location "$url")
text=$(<"$file")

for major in $(yq "$catalog | .major" "$file"); do
  old=$(yq "$catalog | select(.major == $major) | .image" "$file")
  new=$(yq ".spec.images[] | select(.major == $major) | .image" <<<"$upstream")
  if [[ ! $new =~ $shape || $new != *":$major."* ]]; then
    echo "The upstream catalog has no usable image for PostgreSQL $major: '$new'" >&2
    exit 1
  fi
  text=${text//"$old"/"$new"}
done

printf '%s\n' "$text" >"$file"
