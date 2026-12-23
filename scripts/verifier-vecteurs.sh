#!/usr/bin/env bash
# Compatibilité avec Brocolis, octet pour octet : les vecteurs officiels de brocolis-proto à la
# révision épinglée par Cargo.lock, puis les fixtures de KeyForge 1 (vectors/).
set -euo pipefail
cd "$(dirname "$0")/.."
manifeste=$(cargo metadata --locked --format-version 1 \
  | python3 -c 'import json,sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"]=="brocolis-proto"))')
echo "brocolis-proto : $manifeste"
CARGO_TARGET_DIR="$PWD/target/brocolis" cargo test --manifest-path "$manifeste" --test vecteurs
cargo test --locked -p keyforge-crypto
cargo test --locked -p keyforge-formats
