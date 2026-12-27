#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

# Without it, render skips the check against the Kubernetes schemas.
: "${ZEABUR_CATALOG_KUBERNETES_SCHEMAS:?run this script in nix develop}"

cargo run --locked -p zeabur-catalog -- check
cargo run --locked -p zeabur-catalog -- render --out out/render
cargo run --locked -p zeabur-catalog -- dry-run --render out/render

# The script that creates the Ghost owner, with requests that stall or lose their answer.
bun test scripts/ci
