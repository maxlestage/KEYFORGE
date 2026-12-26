import LocalAuthentication
import XCTest
@testable import KeyForge

/// Les clés du coffre : création, renouvellement et changement de forme, coupés à chaque écriture
/// possible, puis l'échange avec l'extension.
final class KeyRingTests: XCTestCase {
    /// Une enclave simulée : elle ne rend une clé que déverrouillée.
    private struct FakeEnclave: KeyProtector {
        struct Refused: Error {}
        var unlocked = true

        func wrap(_ key: [UInt8]) throws -> Data {
            guard unlocked else { throw Refused() }
            return Data(randomBytes(8)) + Data(key.reversed().map { $0 ^ 0x5A })
        }

        func unwrap(_ data: Data) throws -> [UInt8] {
            guard unlocked else { throw Refused() }
            return data.dropFirst(8).reversed().map { $0 ^ 0x5A }
        }
    }

    /// La base vue par le cœur : ouverte par ses deux clés maîtresses, jamais par un mélange.
    private struct FakeBase {
        var keys: KeyRing.Keys
        func opens(with other: KeyRing.Keys) -> Bool { keys.vault == other.vault && keys.identity == other.identity }
    }

    private let fuse = MemoryKeychain.Fuse()
    private var own = MemoryKeychain(), shared = MemoryKeychain()
    private var ring = KeyRing()

    override func setUp() {
        own = MemoryKeychain(fuse: fuse)
        shared = MemoryKeychain(fuse: fuse)
        ring = KeyRing(own: own, shared: shared)
    }

    private func assertThrows<T>(
        _ expected: KeyRingError, _ body: @autoclosure () throws -> T, line: UInt = #line
    ) {
        XCTAssertThrowsError(try body(), line: line) { XCTAssertEqual($0 as? KeyRingError, expected, line: line) }
    }

    // MARK: Créer et lire

    func testCreateThenRead() throws {
        XCTAssertEqual(try ring.state(), .absent)
        assertThrows(.absent, try ring.current(with: nil))
        let keys = try ring.create(with: nil)
        XCTAssertEqual(try ring.state(), .ready)
        XCTAssertFalse(try ring.needsAuthentication())
        XCTAssertEqual(try ring.current(with: nil), keys)
        XCTAssertNil(try ring.renewed(with: nil))
        XCTAssertEqual(Set([keys.vault, keys.identity, keys.autofill]).count, 3)
        // La clé de remplissage est la seule dans le groupe partagé.
        XCTAssertEqual(Set(own.items.keys), ["vault", "identity"])
        XCTAssertEqual(Set(shared.items.keys), ["autofill"])
    }

    func testWrappedKeysNeedTheOwner() throws {
        let keys = try ring.create(with: FakeEnclave())
        XCTAssertTrue(try ring.needsAuthentication())
        XCTAssertEqual(try ring.current(with: FakeEnclave()), keys)
        assertThrows(.authenticationRequired, try ring.current(with: nil))
        XCTAssertThrowsError(try ring.current(with: FakeEnclave(unlocked: false)))
        for (role, data) in own.items.merging(shared.items, uniquingKeysWith: { old, _ in old }) {
            XCTAssertNil(data.range(of: Data(keys[KeyRing.Role(rawValue: role)!])))
        }
    }

    func testExistingKeysAreNeverReplaced() throws {
        let keys = try ring.create(with: nil)
        assertThrows(.alreadyPresent, try ring.create(with: nil))
        XCTAssertEqual(try ring.current(with: nil), keys)
        own.items["identity"] = nil
        XCTAssertEqual(try ring.state(), .incomplete(missing: [.identity]))
        assertThrows(.incomplete, try ring.current(with: nil))
        assertThrows(.alreadyPresent, try ring.create(with: nil))
        XCTAssertNotNil(own.items["vault"])
    }

    func testReadErrorIsNotAbsence() throws {
        try ring.create(with: nil)
        for broken in [own, shared] {
            broken.readsFail = true
            XCTAssertThrowsError(try ring.state())
            XCTAssertThrowsError(try ring.create(with: nil))
            XCTAssertThrowsError(try ring.needsAuthentication())
            broken.readsFail = false
        }
        XCTAssertEqual(try ring.state(), .ready)
    }

    func testFailedCreationLeavesNothing() throws {
        shared.ignoresWrites = true
        assertThrows(.verification, try ring.create(with: nil))
        XCTAssertEqual(try ring.state(), .absent)
    }

    func testInvalidKeysAreRefused() throws {
        var keys = KeyRing.Keys.random()
        keys.autofill = keys.vault
        assertThrows(.invalid, try ring.create(keys, with: nil))
        keys.autofill = [1, 2, 3]
        assertThrows(.invalid, try ring.create(keys, with: nil))
        XCTAssertEqual(try ring.state(), .absent)
    }

    func testUnknownFormIsRefusedAndKept() throws {
        try ring.create(with: nil)
        let later = Data([9]) + Data(count: 40)
        for damaged in [later, Data(), Data([1, 2, 3])] {
            own.items["vault"] = damaged
            assertThrows(.damaged, try ring.current(with: FakeEnclave()))
            XCTAssertThrowsError(try ring.protect(with: FakeEnclave()))
            XCTAssertEqual(own.items["vault"], damaged)
        }
    }

    /// Effacer une copie de travail ne touche jamais celle d'un autre : le trousseau, le cœur, l'appelant.
    func testWipingLeavesSharedBytesAlone() throws {
        var own = Data([1, 2, 3] + [UInt8](repeating: 7, count: 40))
        let shared = own, slice = own.dropFirst(3)
        own.wipe()
        XCTAssertEqual(own, Data(count: 43))
        XCTAssertEqual(shared, Data([1, 2, 3] + [UInt8](repeating: 7, count: 40)))
        XCTAssertEqual([UInt8](slice), [UInt8](repeating: 7, count: 40))
        var part = shared.dropFirst(3)
        part.wipe()
        XCTAssertEqual([UInt8](part), [UInt8](repeating: 0, count: 40))
        XCTAssertEqual(shared.first, 1)
        var nothing = Data()
        nothing.wipe()
        XCTAssertTrue(nothing.isEmpty)

        let keys = KeyRing.Keys.random()
        XCTAssertFalse(keys.vault.allSatisfy { $0 == 0 })
        var kept: SessionKeys?
        keys.lend { lent in
            XCTAssertEqual([UInt8](lent.vault.value), keys.vault)
            kept = lent
        }
        XCTAssertEqual(kept, keys.forCore, "gardée ailleurs, elle reste entière")
        XCTAssertThrowsError(try keys.lend { _ in throw KeyRingError.invalid })
    }

    func testKeysAreMasked() {
        let keys = KeyRing.Keys(vault: [201], identity: [202], autofill: [203])
        var dumped = ""
        dump(keys, to: &dumped)
        for text in ["\(keys)", String(reflecting: keys), dumped] {
            XCTAssertFalse(text.contains("20"), text)
        }
    }

    // MARK: Renouveler

    func testRenewal() throws {
        for enclave in [nil, FakeEnclave()] {
            try ring.erase()
            let old = try ring.create(with: enclave)
            let new = try ring.prepareRenewal(with: enclave)
            XCTAssertEqual(try ring.state(), .renewalInterrupted)
            XCTAssertEqual(try ring.current(with: enclave), old)
            XCTAssertEqual(try ring.renewed(with: enclave), new)
            // Des clés neuves en attente, peut-être déjà celles de la base, ne sont pas remplacées.
            assertThrows(.renewalPending, try ring.prepareRenewal(with: enclave))
            assertThrows(.renewalPending, try ring.protect(with: FakeEnclave()))
            try ring.promoteRenewal()
            XCTAssertEqual(try ring.state(), .ready)
            XCTAssertEqual(try ring.current(with: enclave), new)
            XCTAssertEqual(try ring.needsAuthentication(), enclave != nil)
            assertThrows(.noRenewal, try ring.promoteRenewal())
        }
    }

    func testAbandonedRenewal() throws {
        let old = try ring.create(with: nil)
        try ring.prepareRenewal(with: nil)
        try ring.abandonRenewal()
        XCTAssertEqual(try ring.state(), .ready)
        XCTAssertEqual(try ring.current(with: nil), old)
        XCTAssertEqual(own.items.count + shared.items.count, 3)
    }

    func testRenewalNeverLeavesTheEnclave() throws {
        try ring.create(with: FakeEnclave())
        assertThrows(.authenticationRequired, try ring.prepareRenewal(with: nil))
        XCTAssertEqual(try ring.state(), .ready)
    }

    /// L'app tuée à chaque écriture possible du renouvellement : au lancement suivant, l'une des
    /// deux séries ouvre la base, et le trousseau revient à trois clés.
    func testRenewalInterruptedAnywhere() throws {
        for enclave in [nil, FakeEnclave()] {
            var finished = false
            for cut in 0..<40 where !finished {
                fuse.writesLeft = nil
                try ring.erase()
                var base = FakeBase(keys: try ring.create(with: enclave))
                fuse.writesLeft = cut
                do {
                    base.keys = try ring.prepareRenewal(with: enclave)
                    try ring.promoteRenewal()
                } catch {}
                finished = fuse.writesLeft! > 0
                fuse.writesLeft = nil

                try reopen(base, with: enclave, "coupé après \(cut) écritures")
            }
            XCTAssertTrue(finished)
        }
    }

    /// La même chose, coupée une seconde fois pendant la réparation.
    func testRepairInterruptedAnywhere() throws {
        for first in 0..<12 {
            for second in 0..<12 {
                fuse.writesLeft = nil
                try ring.erase()
                var base = FakeBase(keys: try ring.create(with: nil))
                fuse.writesLeft = first
                do {
                    base.keys = try ring.prepareRenewal(with: nil)
                    try ring.promoteRenewal()
                } catch {}
                fuse.writesLeft = second
                try? reopen(base, with: nil, "")
                fuse.writesLeft = nil
                try reopen(base, with: nil, "coupé après \(first) puis \(second) écritures")
            }
        }
    }

    /// Un seul appel au trousseau échoue, n'importe lequel : aucune clé n'est perdue, et la panne
    /// ne passe pas pour une absence.
    func testOneFailedCallAnywhere() throws {
        for enclave in [nil, FakeEnclave()] {
            var finished = false
            for call in 0..<200 where !finished {
                try ring.erase()
                var base = FakeBase(keys: try ring.create(with: enclave))
                fuse.callsBeforeError = call
                do {
                    base.keys = try ring.prepareRenewal(with: enclave)
                    try ring.promoteRenewal()
                } catch {}
                finished = fuse.callsBeforeError != nil
                fuse.callsBeforeError = nil
                try reopen(base, with: enclave, "échec de l'appel \(call) du renouvellement")
            }
            XCTAssertTrue(finished)

            finished = false
            for call in 0..<200 where !finished {
                try ring.erase()
                let keys = try ring.create(with: enclave)
                func convert() throws {
                    try enclave == nil ? ring.protect(with: FakeEnclave()) : ring.unprotect(with: FakeEnclave())
                }
                fuse.callsBeforeError = call
                do { try convert() } catch {}
                finished = fuse.callsBeforeError != nil
                fuse.callsBeforeError = nil
                XCTAssertEqual(try ring.current(with: FakeEnclave()), keys, "échec de l'appel \(call) du changement")
                try convert()
                XCTAssertEqual(try ring.current(with: FakeEnclave()), keys)
                XCTAssertEqual(own.items.count + shared.items.count, 3)
            }
            XCTAssertTrue(finished)

            finished = false
            for call in 0..<200 where !finished {
                try ring.erase()
                fuse.callsBeforeError = call
                let keys = try? ring.create(with: enclave)
                finished = fuse.callsBeforeError != nil
                fuse.callsBeforeError = nil
                if let keys {
                    XCTAssertEqual(try ring.current(with: enclave), keys)
                } else {
                    XCTAssertEqual(try ring.state(), .absent, "échec de l'appel \(call) de la création")
                }
            }
            XCTAssertTrue(finished)
        }
    }

    /// Ce que fait l'app au lancement.
    private func reopen(_ base: FakeBase, with enclave: FakeEnclave?, _ message: String) throws {
        if base.opens(with: try ring.current(with: enclave)) {
            try ring.abandonRenewal()
        } else {
            let renewed = try XCTUnwrap(ring.renewed(with: enclave), message)
            guard base.opens(with: renewed) else { return XCTFail("aucune clé n'ouvre la base, \(message)") }
            try ring.promoteRenewal()
        }
        guard fuse.writesLeft == nil else { return }
        XCTAssertEqual(try ring.current(with: enclave), base.keys, message)
        XCTAssertEqual(try ring.state(), .ready, message)
        XCTAssertEqual(own.items.count + shared.items.count, 3, message)
    }

    // MARK: Changer de forme

    func testEnclaveAndBack() throws {
        let keys = try ring.create(with: nil)
        try ring.saveGeneration(7)
        try ring.protect(with: FakeEnclave())
        XCTAssertTrue(try ring.needsAuthentication())
        XCTAssertEqual(try ring.current(with: FakeEnclave()), keys)
        try ring.protect(with: FakeEnclave())
        XCTAssertThrowsError(try ring.unprotect(with: FakeEnclave(unlocked: false)))
        XCTAssertEqual(try ring.current(with: FakeEnclave()), keys)
        try ring.unprotect(with: FakeEnclave())
        XCTAssertFalse(try ring.needsAuthentication())
        XCTAssertEqual(try ring.current(with: nil), keys)
        XCTAssertEqual(try ring.generation(), 7)
    }

    func testChangeOfFormInterruptedAnywhere() throws {
        for toEnclave in [true, false] {
            var finished = false
            for cut in 0..<40 where !finished {
                fuse.writesLeft = nil
                try ring.erase()
                let keys = try ring.create(with: toEnclave ? nil : FakeEnclave())
                func convert() throws {
                    try toEnclave ? ring.protect(with: FakeEnclave()) : ring.unprotect(with: FakeEnclave())
                }
                fuse.writesLeft = cut
                do { try convert() } catch {}
                finished = fuse.writesLeft! > 0
                XCTAssertEqual(try ring.current(with: FakeEnclave()), keys, "coupé après \(cut) écritures")

                fuse.writesLeft = nil
                try convert()
                XCTAssertEqual(try ring.current(with: FakeEnclave()), keys)
                XCTAssertEqual(try ring.needsAuthentication(), toEnclave)
                XCTAssertEqual(own.items.count + shared.items.count, 3, "aucune copie ne reste")
            }
            XCTAssertTrue(finished)
        }
    }

    // MARK: Génération

    func testGenerationOnlyGrows() throws {
        XCTAssertNil(try ring.generation())
        for (saved, expected) in [(300, 300), (299, 300), (70_000, 70_000), (UInt64.max, .max)] as [(UInt64, UInt64)] {
            try ring.saveGeneration(saved)
            XCTAssertEqual(try ring.generation(), expected)
        }
        try ring.forgetGeneration()
        try ring.saveGeneration(1)
        XCTAssertEqual(try ring.generation(), 1)
        // Un coffre neuf n'hérite pas de la génération d'un ancien.
        try ring.create(with: nil)
        XCTAssertNil(try ring.generation())
        own.items[KeyRing.generationAccount] = Data([1])
        assertThrows(.damaged, try ring.generation())
    }

    func testErase() throws {
        try ring.create(with: nil)
        try ring.saveGeneration(3)
        try ring.prepareRenewal(with: nil)
        try ring.erase()
        XCTAssertTrue(own.items.isEmpty && shared.items.isEmpty)
        XCTAssertEqual(try ring.state(), .absent)
    }

    // MARK: Extension

    func testExtensionReadsOnlyItsKey() throws {
        assertThrows(.absent, try KeyRing.autofillKeys(in: shared, with: nil))
        let old = try ring.create(with: FakeEnclave())
        // L'extension n'a pas accès au groupe de l'app.
        own.readsFail = true
        XCTAssertTrue(try KeyRing.autofillNeedsAuthentication(in: shared))
        XCTAssertEqual(try KeyRing.autofillKeys(in: shared, with: FakeEnclave()), [old.autofill])
        own.readsFail = false
        // Pendant un renouvellement, l'instantané est sous l'une ou l'autre clé.
        let new = try ring.prepareRenewal(with: FakeEnclave())
        XCTAssertEqual(try KeyRing.autofillKeys(in: shared, with: FakeEnclave()), [old.autofill, new.autofill])
        try ring.promoteRenewal()
        XCTAssertEqual(try KeyRing.autofillKeys(in: shared, with: FakeEnclave()), [new.autofill])
    }

    func testExchange() throws {
        let exchange = AutoFillExchange(items: shared)
        XCTAssertNil(try exchange.snapshot())
        try exchange.writeSnapshot(Data([1]))
        try exchange.writeSnapshot(Data([2]))
        XCTAssertEqual(try exchange.snapshot(), Data([2]))

        let first = AutoFillDeposit(id: UUID(), data: Data([3])), second = AutoFillDeposit(id: UUID(), data: Data([4]))
        try exchange.add(first)
        try exchange.add(first)
        try exchange.add(second)
        XCTAssertThrowsError(try exchange.add(AutoFillDeposit(id: first.id, data: Data([5])))) {
            XCTAssertEqual($0 as? AutoFillExchangeError, .depositExists)
        }
        XCTAssertEqual(try exchange.deposit(first.id), first)
        XCTAssertEqual(try exchange.deposits().count, 2)
        // Un nom inconnu n'est ni un dépôt, ni effacé.
        shared.items["deposit.plus-tard"] = Data()
        try exchange.remove([first.id])
        XCTAssertEqual(try exchange.deposits(), [second])
        XCTAssertNotNil(shared.items["deposit.plus-tard"])
        XCTAssertEqual(try exchange.snapshot(), Data([2]))

        shared.readsFail = true
        XCTAssertThrowsError(try exchange.snapshot())
        XCTAssertThrowsError(try exchange.deposits())
        shared.readsFail = false
        shared.ignoresWrites = true
        XCTAssertThrowsError(try exchange.add(AutoFillDeposit(id: UUID(), data: Data([6]))))
        try exchange.erase()
        XCTAssertTrue(shared.items.isEmpty)
    }

    // MARK: Vrai trousseau, vraie enclave

    func testDeviceKeychain() throws {
        let items = try deviceKeychain("keyring")
        let ring = KeyRing(own: items, shared: items)
        XCTAssertNil(try items.read("vault"))
        XCTAssertEqual(try items.accounts(), [])
        let old = try ring.create(with: nil)
        XCTAssertEqual(try items.accounts(), ["autofill", "identity", "vault"])
        XCTAssertFalse(try items.insert(Data([1]), as: "vault"))
        XCTAssertEqual(try ring.current(with: nil), old)
        let new = try ring.prepareRenewal(with: nil)
        try ring.promoteRenewal()
        XCTAssertEqual(try ring.current(with: nil), new)
        try ring.erase()
        XCTAssertEqual(try ring.state(), .absent)
    }

    func testDeviceEnclave() throws {
        let context = LAContext()
        context.interactionNotAllowed = true
        let enclave = EnclaveProtector(context: context, userPresence: false)
        do {
            _ = try enclave.wrap(randomBytes(32))
        } catch VaultEnclaveError.unavailable {
            throw XCTSkip("Pas de Secure Enclave utilisable sur ce banc d'essai.")
        }
        let keys = try ring.create(with: nil)
        try ring.protect(with: enclave)
        XCTAssertTrue(try ring.needsAuthentication())
        XCTAssertEqual(try ring.current(with: enclave), keys)
        XCTAssertEqual(try KeyRing.autofillKeys(in: shared, with: enclave), [keys.autofill])
        try ring.unprotect(with: enclave)
        XCTAssertEqual(try ring.current(with: nil), keys)
        XCTAssertThrowsError(try enclave.unwrap(Data([1, 2, 3]))) {
            XCTAssertEqual($0 as? VaultEnclaveError, .format)
        }
    }
}
