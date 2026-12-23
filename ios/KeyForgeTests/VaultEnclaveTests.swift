import CryptoKit
import LocalAuthentication
import XCTest
@testable import KeyForge

/// Une clé gardée par la Secure Enclave : l'enveloppe, puis la vraie puce quand le banc d'essai la
/// fournit. Le passage des clés du coffre dans l'enclave est essayé par `KeyRingTests`.
final class VaultEnclaveTests: XCTestCase {
    // MARK: Enveloppe

    func testWrapRoundTrip() throws {
        let recipient = P256.KeyAgreement.PrivateKey()
        let key = randomBytes(32)
        let wrapped = try VaultKeyWrap.wrap(key, for: recipient.publicKey)
        XCTAssertEqual(wrapped.count, VaultKeyWrap.length)
        XCTAssertEqual(wrapped.count, 125)
        let opened = try VaultKeyWrap.unwrap(wrapped, recipient: recipient.publicKey) {
            try recipient.sharedSecretFromKeyAgreement(with: $0)
        }
        XCTAssertEqual(opened, key)
    }

    func testEveryWrapIsFresh() throws {
        let recipient = P256.KeyAgreement.PrivateKey()
        let key = randomBytes(32)
        XCTAssertNotEqual(try VaultKeyWrap.wrap(key, for: recipient.publicKey),
                          try VaultKeyWrap.wrap(key, for: recipient.publicKey))
    }

    func testWrapNeverShowsTheKey() throws {
        let recipient = P256.KeyAgreement.PrivateKey()
        let key = randomBytes(32)
        let wrapped = try VaultKeyWrap.wrap(key, for: recipient.publicKey)
        XCTAssertNil(wrapped.range(of: Data(key)))
    }

    func testAnotherKeyCannotUnwrap() throws {
        let recipient = P256.KeyAgreement.PrivateKey()
        let thief = P256.KeyAgreement.PrivateKey()
        let wrapped = try VaultKeyWrap.wrap(randomBytes(32), for: recipient.publicKey)
        XCTAssertThrowsError(try VaultKeyWrap.unwrap(wrapped, recipient: recipient.publicKey) {
            try thief.sharedSecretFromKeyAgreement(with: $0)
        }) { XCTAssertEqual($0 as? VaultEnclaveError, .format) }
    }

    func testTamperedOrTruncatedWrapIsRefused() throws {
        let recipient = P256.KeyAgreement.PrivateKey()
        var wrapped = try VaultKeyWrap.wrap(randomBytes(32), for: recipient.publicKey)
        wrapped[wrapped.count - 1] ^= 1
        XCTAssertThrowsError(try VaultKeyWrap.unwrap(wrapped, recipient: recipient.publicKey) {
            try recipient.sharedSecretFromKeyAgreement(with: $0)
        })
        XCTAssertThrowsError(try VaultKeyWrap.unwrap(wrapped.dropLast(), recipient: recipient.publicKey) {
            try recipient.sharedSecretFromKeyAgreement(with: $0)
        }) { XCTAssertEqual($0 as? VaultEnclaveError, .format) }
        XCTAssertThrowsError(try VaultKeyWrap.wrap([1, 2, 3], for: recipient.publicKey))
    }

    // MARK: Vraie Secure Enclave

    /// Un contexte pour la Secure Enclave du banc d'essai, si elle sait créer une clé.
    private func enclaveContext() throws -> LAContext {
        guard SecureEnclave.isAvailable else { throw XCTSkip("Pas de Secure Enclave sur ce banc d'essai.") }
        let context = LAContext()
        context.interactionNotAllowed = true
        do {
            _ = try VaultEnclave.protect(randomBytes(32), context: context, userPresence: false)
        } catch VaultEnclaveError.unavailable {
            throw XCTSkip("La Secure Enclave du banc d'essai ne crée pas de clé.")
        }
        return context
    }

    func testEnclaveRecordRoundTrip() throws {
        let context = try enclaveContext()
        let key = randomBytes(32)
        let record = try VaultEnclave.protect(key, context: context, userPresence: false)
        let data = try JSONEncoder().encode(record)
        XCTAssertNil(data.range(of: Data(key)), "la clé n'apparaît pas dans ce qui est rangé")
        let stored = try JSONDecoder().decode(VaultEnclaveRecord.self, from: data)
        XCTAssertEqual(try VaultEnclave.reveal(stored, context: context), key)
        // C'est aussi la forme sous laquelle KeyForge 1 a rangé la sienne.
        XCTAssertEqual(try EnclaveProtector(context: context, userPresence: false).unwrap(data), key)
        var other = stored
        other.wrapped = try VaultKeyWrap.wrap(key, for: P256.KeyAgreement.PrivateKey().publicKey)
        XCTAssertThrowsError(try VaultEnclave.reveal(other, context: context))
    }
}
