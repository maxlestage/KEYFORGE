#!/usr/bin/env bash
# Essaie sans Mac la couche qui relie l'app au cœur (ios/KeyForge/Session), et ce que fait
# l'extension de remplissage (ios/KeyForge/AutoFill) : les tests XCTest de l'app, compilés et lancés
# sous Linux contre le vrai cœur Rust, avec un trousseau simulé (bindings/session). Il faut swift 6. Les arguments vont à `swift test`, par exemple :
#   scripts/tester-session-swift.sh --filter UpgradeTests
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
target="${CARGO_TARGET_DIR:-$root/target}"
work="$target/session-swift"

cargo rustc --locked -p keyforge-ffi --lib --crate-type staticlib

# Un paquet Swift fait de liens vers les sources de l'app : rien n'est copié, rien n'est modifié.
rm -rf "$work/Sources" "$work/Tests"
mkdir -p "$work/Sources/KeyForge" "$work/Sources/keyforge_ffiFFI/include" "$work/Tests/KeyForgeTests"
app=(
  Core/Generated/keyforge_ffi.swift Core/CoreTypes.swift Services/KeychainItems.swift
  Services/KeyRing.swift Services/BiometricAuth.swift Services/CloudSync.swift
  Services/VaultFolder.swift Services/AutoFillExchange.swift
  Views/Home/ControlRoute.swift Views/Home/HomeDigest.swift Views/Guard/SecurityDigest.swift
  Views/Guard/JournalChoice.swift Views/Guard/LeakCheck.swift Views/Privacy/PrivacyChoices.swift
  Views/Privacy/ProtectionGuide.swift Views/Privacy/VaultCare.swift
)
for file in "${app[@]}"; do ln -s "$root/ios/KeyForge/$file" "$work/Sources/KeyForge/"; done
for file in ios/KeyForge/{Session,Stores,AutoFill}/*.swift bindings/session/VaultEnclave/*.swift; do
  ln -s "$root/$file" "$work/Sources/KeyForge/"
done
for module in Security LocalAuthentication; do ln -s "$root/bindings/session/$module" "$work/Sources/$module"; done
ln -s "$root/bindings/generated/keyforge_ffiFFI.h" "$work/Sources/keyforge_ffiFFI/include/"
echo > "$work/Sources/keyforge_ffiFFI/vide.c"
tests=(
  MemoryKeychain SessionSupport SampleVault KeyRingTests CloudSyncTests StartupTests UpgradeTests VaultStoreTests
  VaultModuleTests ScreenLogicTests ToolLogicTests AutofillDeskTests AutoFillModelTests SharingTests NoLossTests ControlTests ReminderTests
)
for file in "${tests[@]}"; do
  ln -s "$root/ios/KeyForgeTests/$file.swift" "$work/Tests/KeyForgeTests/"
done

cat > "$work/Package.swift" <<PACKAGE
// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "Session",
    targets: [
        .target(name: "keyforge_ffiFFI"),
        .target(name: "Security"),
        .target(name: "LocalAuthentication"),
        .target(
            name: "KeyForge", dependencies: ["keyforge_ffiFFI", "Security", "LocalAuthentication"],
            linkerSettings: [
                .unsafeFlags(["$target/debug/libkeyforge_ffi.a"]),
                .linkedLibrary("m"), .linkedLibrary("dl"), .linkedLibrary("pthread"),
            ]
        ),
        .testTarget(name: "KeyForgeTests", dependencies: ["KeyForge"]),
    ],
    swiftLanguageVersions: [.v5]
)
PACKAGE

# SwiftPM ne voit pas changer la bibliothèque statique.
find "$work/.build" -name '*.xctest' -type f -not -newer "$target/debug/libkeyforge_ffi.a" -delete 2>/dev/null || true
export KEYFORGE_VECTORS="$root/vectors"
swift test --package-path "$work" "$@"
