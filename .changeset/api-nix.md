---
default: minor
---

# `nix build .#api` builds the static API offline

`nix build .#api` builds the API that `api-v2.tar.gz` holds, from `.#charts`, a fixed-output derivation of the charts and manifests the components pin. A project can build the API at any catalog commit with Nix alone, and the release packs the same output. `zeabur-catalog fetch` fills the chart cache, and `zeabur-catalog api` takes `--cache`, `--offline` and `--commit`.
