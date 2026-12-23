import CLegacy
import Foundation

// Remplace, sur Linux, ce que l'app prend à CryptoKit et CommonCrypto : les mêmes
// protocoles (`BrocolisCrypto`, `BrocolisCurves`), servis par une bibliothèque C faite
// avec RustCrypto. Tout le reste (formats, cliquet, ML-KEM, Argon2id, JSON) est le code
// Swift de l'app, compilé tel quel.

enum LegacyCryptoError: Error { case refused }

enum AppleCrypto: BrocolisCrypto {
    static func seal(key: [UInt8], nonce: [UInt8], aad: [UInt8], plaintext: [UInt8]) throws -> [UInt8] {
        var out = [UInt8](repeating: 0, count: plaintext.count + 16)
        guard key.count == 32, nonce.count == 12,
              kf_gcm_seal(key, nonce, aad, aad.count, plaintext, plaintext.count, &out) == 0
        else { throw LegacyCryptoError.refused }
        return out
    }

    static func open(key: [UInt8], nonce: [UInt8], aad: [UInt8], sealed: [UInt8]) throws -> [UInt8] {
        guard key.count == 32, nonce.count == 12, sealed.count >= 16 else { throw LegacyCryptoError.refused }
        var out = [UInt8](repeating: 0, count: sealed.count)
        guard kf_gcm_open(key, nonce, aad, aad.count, sealed, sealed.count, &out) == 0
        else { throw LegacyCryptoError.refused }
        return Array(out.prefix(sealed.count - 16))
    }

    static func pbkdf2SHA256(password: [UInt8], salt: [UInt8], rounds: Int, length: Int) -> [UInt8]? {
        var out = [UInt8](repeating: 0, count: length)
        kf_pbkdf2_sha256(password, password.count, salt, salt.count, UInt32(rounds), &out, length)
        return out
    }
}

extension AppleCrypto: BrocolisCurves {
    static func x25519Public(secret: [UInt8]) throws -> [UInt8] {
        guard secret.count == 32 else { throw LegacyCryptoError.refused }
        var out = [UInt8](repeating: 0, count: 32)
        kf_x25519_public(secret, &out)
        return out
    }

    static func x25519Raw(secret: [UInt8], public: [UInt8]) throws -> [UInt8] {
        var out = [UInt8](repeating: 0, count: 32)
        guard secret.count == 32, `public`.count == 32, kf_x25519(secret, `public`, &out) == 0
        else { throw LegacyCryptoError.refused }
        return out
    }

    static func ed25519Public(seed: [UInt8]) throws -> [UInt8] {
        guard seed.count == 32 else { throw LegacyCryptoError.refused }
        var out = [UInt8](repeating: 0, count: 32)
        kf_ed25519_public(seed, &out)
        return out
    }

    static func ed25519Sign(seed: [UInt8], message: [UInt8]) throws -> [UInt8] {
        guard seed.count == 32 else { throw LegacyCryptoError.refused }
        var out = [UInt8](repeating: 0, count: 64)
        kf_ed25519_sign(seed, message, message.count, &out)
        return out
    }

    static func ed25519Verify(public: [UInt8], message: [UInt8], signature: [UInt8]) -> Bool {
        `public`.count == 32 && signature.count == 64
            && kf_ed25519_verify(`public`, message, message.count, signature) == 0
    }
}

// Ce que `TOTP.swift` prend à CryptoKit : HMAC et ses trois fonctions de hachage.

protocol LegacyHash { static var kind: UInt32 { get } }
struct SHA256: LegacyHash { static let kind: UInt32 = 256 }
struct SHA512: LegacyHash { static let kind: UInt32 = 512 }
enum Insecure { struct SHA1: LegacyHash { static let kind: UInt32 = 1 } }

struct SymmetricKey {
    let bytes: [UInt8]
    init(data: [UInt8]) { bytes = data }
}

enum HMAC<H: LegacyHash> {
    static func authenticationCode(for message: [UInt8], using key: SymmetricKey) -> [UInt8] {
        var out = [UInt8](repeating: 0, count: 64)
        let length = kf_hmac(H.kind, key.bytes, key.bytes.count, message, message.count, &out)
        return Array(out.prefix(length))
    }
}

/// Remplace le hasard du système par une suite reproductible : relancer le script redonne
/// les mêmes fichiers. **Vecteurs seulement** : ces clés n'ont aucune valeur.
nonisolated(unsafe) private var reproducible = BrocolisHasard.Deterministic(seed: "KeyForge/legacy-vectors/FACTICE")

func arc4random_buf(_ base: UnsafeMutableRawPointer, _ count: Int) {
    let bytes = reproducible.bytes(count)
    base.copyMemory(from: bytes, byteCount: count)
}
