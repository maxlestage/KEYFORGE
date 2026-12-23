#!/usr/bin/env bash
# Régénère l'API Swift du cœur Rust (UniFFI) : bindings/generated/ et la copie que compile
# Xcode. Fonctionne sous Linux et macOS. `--verifier` échoue si le dépôt n'est pas à jour.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"
swift=ios/KeyForge/Core/Generated/keyforge_ffi.swift

cargo rustc --locked -p keyforge-ffi --lib --crate-type staticlib
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cargo run --locked -q -p keyforge-ffi --features bindgen --bin uniffi-bindgen -- \
  generate --library "$target/debug/libkeyforge_ffi.a" --language swift --no-format --out-dir "$tmp"
# Ni blancs en fin de ligne, ni fin de fichier manquante : git les signalerait à chaque fois.
for file in "$tmp"/*; do
  sed -e 's/[[:space:]]*$//' -e '$a\' "$file" > "$file.net" && mv "$file.net" "$file"
done

if [ "${1:-}" = --verifier ]; then
  if diff -r "$tmp" bindings/generated && diff "$tmp/keyforge_ffi.swift" "$swift"; then
    echo "Bindings à jour."
  else
    echo "Bindings périmés : lancer scripts/generer-bindings.sh et versionner le résultat." >&2
    exit 1
  fi
else
  mkdir -p bindings/generated "$(dirname "$swift")"
  cp "$tmp"/* bindings/generated/
  cp "$tmp/keyforge_ffi.swift" "$swift"
fi
