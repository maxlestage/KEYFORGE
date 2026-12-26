#!/usr/bin/env bash
# Tout ce qui se vérifie sans Mac : format, lints, tests du cœur, politique hors ligne,
# compilation pour iOS, bindings à jour et pont Swift (si swiftc est présent).
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
# Les cibles de fuzzing suivent les signatures du cœur ; la CI, elle, les fait tourner.
cargo check --locked --manifest-path fuzz/Cargo.toml
scripts/verifier-hors-ligne.sh
rustup target add aarch64-apple-ios-sim >/dev/null 2>&1 || true
cargo rustc --locked -p keyforge-ffi --lib --release --crate-type staticlib --target aarch64-apple-ios-sim
scripts/generer-licences.sh --verifier
scripts/generer-bindings.sh --verifier
if command -v swiftc >/dev/null; then
  scripts/tester-pont-swift.sh
  scripts/tester-session-swift.sh
fi
