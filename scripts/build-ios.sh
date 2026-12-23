#!/usr/bin/env bash
# Construit le cœur Rust pour iOS et l'emballe pour Xcode :
#   ios/Frameworks/KeyForgeCore.xcframework   (bibliothèque statique, en-tête, module)
# À lancer avant d'ouvrir ou de compiler le projet Xcode, et après chaque changement de crates/.
# Il faut Rust (rustup) et Xcode.
#
#   scripts/build-ios.sh            appareil et simulateur
#   scripts/build-ios.sh device     appareil seulement (archive TestFlight)
#   scripts/build-ios.sh simulator  simulateur seulement
#   scripts/build-ios.sh simulator-native  simulateur, pour le processeur de ce Mac (CI)
set -euo pipefail
cd "$(dirname "$0")/.."

what="${1:-all}"
export IPHONEOS_DEPLOYMENT_TARGET=17.0
out="ios/Frameworks/KeyForgeCore.xcframework"
work="target/xcframework"
lib="libkeyforge_ffi.a"

case "$what" in
  all) targets=(aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios) ;;
  device) targets=(aarch64-apple-ios) ;;
  simulator) targets=(aarch64-apple-ios-sim x86_64-apple-ios) ;;
  simulator-native)
    targets=(aarch64-apple-ios-sim); [ "$(uname -m)" = arm64 ] || targets=(x86_64-apple-ios) ;;
  *) echo "usage : $0 [all|device|simulator|simulator-native]" >&2; exit 2 ;;
esac

rustup target add "${targets[@]}"
for target in "${targets[@]}"; do
  cargo rustc --locked -p keyforge-ffi --lib --release --crate-type staticlib --target "$target"
done

rm -rf "$work" "$out"
mkdir -p "$work/headers" "$(dirname "$out")"
cp bindings/generated/keyforge_ffiFFI.h "$work/headers/"
cp bindings/generated/keyforge_ffiFFI.modulemap "$work/headers/module.modulemap"

args=()
if [ "$what" = all ] || [ "$what" = device ]; then
  args+=(-library "target/aarch64-apple-ios/release/$lib" -headers "$work/headers")
fi
if [ "$what" != device ]; then
  mkdir -p "$work/simulator"
  slices=()
  for target in "${targets[@]}"; do
    [ "$target" = aarch64-apple-ios ] || slices+=("target/$target/release/$lib")
  done
  lipo -create "${slices[@]}" -output "$work/simulator/$lib"
  args+=(-library "$work/simulator/$lib" -headers "$work/headers")
fi
xcodebuild -create-xcframework "${args[@]}" -output "$out"
echo "Prêt : $out"
