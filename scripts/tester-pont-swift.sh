#!/usr/bin/env bash
# Essaie le pont Swift sans Mac ni simulateur : compile l'API produite, telle que l'app l'utilise,
# avec un programme (bindings/tests) qui s'en sert contre le vrai cœur. Il faut swiftc 6.
# À lancer après scripts/generer-bindings.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"
work="$target/pont-swift"
mkdir -p "$work"

# 1. L'app et l'extension compilent ces fichiers avec les leurs : un type du même nom des deux
#    côtés les arrêterait, même `private`.
types() {
  grep -hoE '^((@[A-Za-z_]+(\([^)]*\))?|public|open|package|private|fileprivate|final|indirect|nonisolated) +)*(struct|class|enum|protocol|typealias|actor) [A-Za-z0-9_]+' "$@" \
    | awk '{print $NF}' | sort -u
}
api=(ios/KeyForge/Core/Generated/keyforge_ffi.swift ios/KeyForge/Core/CoreTypes.swift)
doubles=$(comm -12 <(types "${api[@]}") \
  <(types $(find ios/KeyForge ios/KeyForgeAutoFill -name '*.swift' ! -name keyforge_ffi.swift ! -name CoreTypes.swift)))
if [ -n "$doubles" ]; then
  echo "::error::Types définis deux fois dans l'app : $(echo $doubles)"; exit 1
fi

# 2. Le cœur. Sa copie de l'API doit être celle que le programme compile : UniFFI le vérifie au
#    premier appel.
cargo rustc --locked -p keyforge-ffi --lib --crate-type staticlib

# 3. Le projet Xcode est en Swift 5 ; Swift 6 vérifie en plus les accès entre tâches.
flags=(-module-name PontSwift -parse-as-library
  -Xcc "-fmodule-map-file=bindings/generated/keyforge_ffiFFI.modulemap" -I bindings/generated)
sources=("${api[@]}" bindings/tests/*.swift)
echo "Swift 5…"
swiftc -typecheck -swift-version 5 -warnings-as-errors "${flags[@]}" "${sources[@]}"
echo "Swift 6…"
# Sous Linux, le cœur a besoin des bibliothèques du système.
libs=(); [ "$(uname)" = Darwin ] || libs=(-lm -ldl -lpthread)
swiftc -swift-version 6 -warnings-as-errors "${flags[@]}" "${sources[@]}" \
  "$target/debug/libkeyforge_ffi.a" "${libs[@]}" -o "$work/essai"

"$work/essai" vectors crates/keyforge-identity/tests/fixtures/x509
