#!/usr/bin/env bash
# Régénère l'API Swift du cœur Rust (UniFFI) : bindings/generated/ et la copie que compile
# Xcode. Fonctionne sous Linux et macOS. `--verifier` échoue si le dépôt n'est pas à jour.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked -p keyforge-ffi --features bindgen
ext=so; [ "$(uname)" = Darwin ] && ext=dylib
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cargo run --locked -q -p keyforge-ffi --features bindgen --bin uniffi-bindgen -- \
  generate --library "target/debug/libkeyforge_ffi.$ext" --language swift --no-format --out-dir "$tmp"
if [ "${1:-}" = --verifier ]; then
  diff -r "$tmp" bindings/generated && diff "$tmp/keyforge_ffi.swift" ios/KeyForge/Core/Generated/keyforge_ffi.swift \
    && echo "Bindings à jour."
else
  mkdir -p bindings/generated ios/KeyForge/Core/Generated
  cp "$tmp"/* bindings/generated/
  cp "$tmp/keyforge_ffi.swift" ios/KeyForge/Core/Generated/
fi
