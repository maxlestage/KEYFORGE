#!/usr/bin/env bash
# Produit vectors/legacy avec le VRAI code Swift de KeyForge 1 (ios/KeyForge/Core), compilé
# sur Linux, puis fait relire à ce même code une sauvegarde écrite par le cœur Rust.
#
#     scripts/vecteurs-legacy.sh [dossier de travail]
#
# Il faut swiftc et cargo. CryptoKit n'existe pas sur Linux : une petite bibliothèque C,
# faite avec RustCrypto dans une crate jetable du dossier de travail (jamais dans le
# dépôt), fournit AES-GCM, X25519, Ed25519, PBKDF2 et HMAC. Le hasard est reproductible :
# relancer le script redonne les mêmes fichiers.
#
# KEYFORGE_1=<révision git> prend le code Swift d'une révision passée, quand l'app actuelle
# n'est plus KeyForge 1.
set -euo pipefail

racine="$(cd "$(dirname "$0")/.." && pwd)"
travail="${1:-$(mktemp -d)}"
sources="$racine/scripts/legacy-vectors"
sortie="$racine/vectors/legacy"
mkdir -p "$travail/shim/src" "$travail/include" "$travail/swift" "$travail/rust" "$sortie"

# --- La bibliothèque C (RustCrypto) ---------------------------------------------------
revision="$(sed -n 's|^source = "git+https://github.com/maxlestage/brocolis#\(.*\)"$|\1|p' "$racine/Cargo.lock" | head -1)"
cat > "$travail/shim/Cargo.toml" <<TOML
[package]
name = "legacy-shim"
version = "0.0.0"
edition = "2024"
publish = false

[lib]
crate-type = ["staticlib"]

[[bin]]
name = "protected-key-v1"
path = "src/v1.rs"

[dependencies]
brocolis-proto = { git = "https://github.com/maxlestage/brocolis", rev = "$revision" }
ed25519-dalek = { version = "3", default-features = false, features = ["fast"] }
pbkdf2 = { version = "0.13", default-features = false, features = ["hmac"] }
hmac = "0.13"
sha1 = "0.11"
sha2 = "0.11"

[workspace]
TOML
cat > "$travail/shim/src/v1.rs" <<'RUST'
//! La clé protégée v1 : KeyForge 1 la lit mais ne l'écrit plus ; brocolis-proto sait encore.
fn main() {
    let dossier = std::env::args().nth(1).unwrap();
    let cle: [u8; 32] = core::array::from_fn(|i| i as u8);
    let phrase = "phrase FACTICE des vecteurs KeyForge 🥦";
    let texte = brocolis_proto::cle_protegee::protect_key_v1_with(&cle, phrase, &[0x11; 16], &[0x22; 12]).unwrap();
    let hex: String = cle.iter().map(|o| format!("{o:02x}")).collect();
    std::fs::write(format!("{dossier}/v1-protected-key.txt"), texte).unwrap();
    std::fs::write(format!("{dossier}/v1-key.hex"), hex).unwrap();
}
RUST
cat > "$travail/shim/src/lib.rs" <<'RUST'
//! AES-GCM, X25519, Ed25519, PBKDF2 et HMAC en C, pour compiler KeyForge 1 sur Linux.
use brocolis_proto::kdf;
use ed25519_dalek::{Signer, SigningKey};
use hmac::{Hmac, KeyInit, Mac};

unsafe fn octets<'a>(p: *const u8, n: usize) -> &'a [u8] {
    if n == 0 { &[] } else { unsafe { std::slice::from_raw_parts(p, n) } }
}
unsafe fn tableau<const N: usize>(p: *const u8) -> [u8; N] {
    unsafe { octets(p, N) }.try_into().unwrap()
}
unsafe fn ecrire(out: *mut u8, donnees: &[u8]) {
    unsafe { std::ptr::copy_nonoverlapping(donnees.as_ptr(), out, donnees.len()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kf_gcm_seal(k: *const u8, n: *const u8, a: *const u8, al: usize, m: *const u8, ml: usize, out: *mut u8) -> i32 {
    unsafe {
        match kdf::aes_gcm_seal(&tableau(k), &tableau(n), octets(a, al), octets(m, ml)) {
            Ok(c) => { ecrire(out, &c); 0 }
            Err(_) => 1,
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kf_gcm_open(k: *const u8, n: *const u8, a: *const u8, al: usize, c: *const u8, cl: usize, out: *mut u8) -> i32 {
    unsafe {
        match kdf::aes_gcm_open(&tableau(k), &tableau(n), octets(a, al), octets(c, cl)) {
            Ok(m) => { ecrire(out, &m); 0 }
            Err(_) => 1,
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kf_x25519_public(s: *const u8, out: *mut u8) {
    unsafe { ecrire(out, &kdf::x25519_public(&tableau(s))) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kf_x25519(s: *const u8, p: *const u8, out: *mut u8) -> i32 {
    unsafe {
        match kdf::x25519(&tableau(s), &tableau(p)) {
            Ok(z) => { ecrire(out, &*z); 0 }
            Err(_) => 1,
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kf_ed25519_public(s: *const u8, out: *mut u8) {
    unsafe { ecrire(out, SigningKey::from_bytes(&tableau(s)).verifying_key().as_bytes()) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kf_ed25519_sign(s: *const u8, m: *const u8, ml: usize, out: *mut u8) {
    unsafe { ecrire(out, &SigningKey::from_bytes(&tableau(s)).sign(octets(m, ml)).to_bytes()) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kf_ed25519_verify(p: *const u8, m: *const u8, ml: usize, s: *const u8) -> i32 {
    unsafe { kdf::ed25519_verify(&tableau(p), octets(m, ml), &tableau(s)).is_err().into() }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kf_pbkdf2_sha256(p: *const u8, pl: usize, s: *const u8, sl: usize, tours: u32, out: *mut u8, ol: usize) {
    unsafe {
        let mut cle = vec![0u8; ol];
        pbkdf2::pbkdf2_hmac::<sha2::Sha256>(octets(p, pl), octets(s, sl), tours, &mut cle);
        ecrire(out, &cle);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kf_hmac(sorte: u32, k: *const u8, kl: usize, m: *const u8, ml: usize, out: *mut u8) -> usize {
    macro_rules! mac {
        ($h:ty) => {{
            let mut mac = <Hmac<$h> as KeyInit>::new_from_slice(unsafe { octets(k, kl) }).unwrap();
            mac.update(unsafe { octets(m, ml) });
            let r = mac.finalize().into_bytes();
            unsafe { ecrire(out, &r) };
            r.len()
        }};
    }
    match sorte { 1 => mac!(sha1::Sha1), 256 => mac!(sha2::Sha256), _ => mac!(sha2::Sha512) }
}
RUST
cat > "$travail/include/legacy.h" <<'C'
#include <stddef.h>
#include <stdint.h>
int32_t kf_gcm_seal(const uint8_t *k, const uint8_t *n, const uint8_t *a, size_t al, const uint8_t *m, size_t ml, uint8_t *out);
int32_t kf_gcm_open(const uint8_t *k, const uint8_t *n, const uint8_t *a, size_t al, const uint8_t *c, size_t cl, uint8_t *out);
void kf_x25519_public(const uint8_t *s, uint8_t *out);
int32_t kf_x25519(const uint8_t *s, const uint8_t *p, uint8_t *out);
void kf_ed25519_public(const uint8_t *s, uint8_t *out);
void kf_ed25519_sign(const uint8_t *s, const uint8_t *m, size_t ml, uint8_t *out);
int32_t kf_ed25519_verify(const uint8_t *p, const uint8_t *m, size_t ml, const uint8_t *s);
void kf_pbkdf2_sha256(const uint8_t *p, size_t pl, const uint8_t *s, size_t sl, uint32_t rounds, uint8_t *out, size_t ol);
size_t kf_hmac(uint32_t kind, const uint8_t *k, size_t kl, const uint8_t *m, size_t ml, uint8_t *out);
C
printf 'module CLegacy { header "legacy.h" export * }\n' > "$travail/include/module.modulemap"
cargo build --release --quiet --manifest-path "$travail/shim/Cargo.toml"

# --- Le code de l'app -----------------------------------------------------------------
fichiers=(Argon2 Blake2b Brocolis BrocolisHasard BrocolisV4 Keccak MLKEM SHA256 TOTP VaultItem VaultSeal)
for f in "${fichiers[@]}"; do
    chemin="ios/KeyForge/Core/$f.swift"
    if [[ -n "${KEYFORGE_1:-}" ]]; then
        git -C "$racine" show "$KEYFORGE_1:$chemin" > "$travail/swift/$f.swift"
    else
        cp "$racine/$chemin" "$travail/swift/$f.swift"
    fi
done
# Seul changement : TOTP.swift importe CryptoKit, que l'adaptateur remplace.
sed -i '/^import CryptoKit$/d' "$travail/swift/TOTP.swift"
cp "$sources"/*.swift "$travail/swift/"
swiftc -O -swift-version 5 -suppress-warnings -I "$travail/include" -o "$travail/legacy-vectors" \
    "$travail"/swift/*.swift "$travail/shim/target/release/liblegacy_shim.a"

# --- Swift écrit, Rust lit --------------------------------------------------------------
"$travail/shim/target/release/protected-key-v1" "$sortie"
# L'ordre des clés d'un dictionnaire Swift change à chaque lancement, sauf avec ce réglage.
SWIFT_DETERMINISTIC_HASHING=1 "$travail/legacy-vectors" generate "$sortie"
rm "$sortie/v1-protected-key.txt" "$sortie/v1-key.hex"
[[ -n "${VECTEURS_SEULEMENT:-}" ]] && exit 0
cargo test --quiet --manifest-path "$racine/Cargo.toml" -p keyforge-formats --test legacy

# --- Rust écrit, Swift lit --------------------------------------------------------------
KEYFORGE_RUST_VECTORS="$travail/rust" cargo test --quiet --manifest-path "$racine/Cargo.toml" \
    -p keyforge-formats --test legacy -- --ignored ecrit_une_sauvegarde_pour_swift
"$travail/legacy-vectors" verify "$travail/rust"
