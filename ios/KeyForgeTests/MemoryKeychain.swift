import Foundation
import XCTest
@testable import KeyForge

/// Un trousseau en mémoire, qui tombe en panne sur commande.
final class MemoryKeychain: KeychainAccess, @unchecked Sendable {
    struct Failure: Error {}

    /// L'app est tuée après un certain nombre d'écritures : aucune des suivantes n'a lieu, pas
    /// même celles qui feraient le ménage. Peut être commun à plusieurs trousseaux.
    final class Fuse: @unchecked Sendable {
        var writesLeft: Int?
        /// Un seul appel échoue, lecture comprise, puis tout remarche : le ménage a lieu.
        var callsBeforeError: Int?
        /// Appelée avant chaque geste : de quoi compter les appels, et y couper l'app.
        var beforeCall: (() throws -> Void)?

        func call() throws {
            try beforeCall?()
            guard let left = callsBeforeError else { return }
            callsBeforeError = left > 0 ? left - 1 : nil
            if left == 0 { throw Failure() }
        }

        func burn() throws {
            guard let left = writesLeft else { return }
            guard left > 0 else { throw Failure() }
            writesLeft = left - 1
        }
    }

    var items: [String: Data]
    let fuse: Fuse
    var readsFail = false
    /// Un trousseau qui prétend avoir écrit.
    var ignoresWrites = false
    private(set) var writes = 0

    init(_ items: [String: Data] = [:], fuse: Fuse = Fuse()) {
        self.items = items
        self.fuse = fuse
    }

    func read(_ account: String) throws -> Data? {
        try fuse.call()
        if readsFail { throw Failure() }
        return items[account]
    }

    func accounts() throws -> [String] {
        try fuse.call()
        if readsFail { throw Failure() }
        return items.keys.sorted()
    }

    func write(_ data: Data, to account: String) throws {
        try fuse.call()
        try fuse.burn()
        writes += 1
        if !ignoresWrites { items[account] = data }
    }

    func insert(_ data: Data, as account: String) throws -> Bool {
        guard items[account] == nil else { return false }
        try write(data, to: account)
        return true
    }

    func delete(_ account: String) throws {
        try fuse.call()
        guard items[account] != nil else { return }
        try fuse.burn()
        items[account] = nil
    }

    func deleteAll() throws {
        try fuse.call()
        guard !items.isEmpty else { return }
        try fuse.burn()
        items = [:]
    }
}

extension XCTestCase {
    /// Des éléments de test du vrai trousseau de cet appareil (jamais d'iCloud), effacés à la fin.
    func deviceKeychain(_ name: String) throws -> KeychainItems {
        let items = KeychainItems(service: "com.maxlestage.KeyForge.tests.\(name).\(UUID().uuidString)", group: .own)
        addTeardownBlock { try? items.deleteAll() }
        do {
            try items.write(Data(), to: "essai")
            try items.delete("essai")
        } catch {
            throw XCTSkip("Trousseau indisponible sur ce banc d'essai : \(error.localizedDescription)")
        }
        return items
    }
}

/// Des octets quelconques, pour les clés de test.
func randomBytes(_ count: Int) -> [UInt8] {
    (0..<count).map { _ in .random(in: 0...255) }
}
