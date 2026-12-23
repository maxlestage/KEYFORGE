import XCTest
@testable import KeyForge

/// Le stockage des éléments synchronisés, puis la lecture de l'ancien coffre iCloud. Jamais le
/// vrai trousseau iCloud du compte.
final class CloudSyncTests: XCTestCase {
    private let items = MemoryKeychain(), keys = MemoryKeychain()
    private var sync: CloudSync { CloudSync(items: items, keys: keys) }

    private func item(_ name: String, _ byte: UInt8) -> CloudSync.Item {
        CloudSync.Item(name: name, data: Data([byte]))
    }

    // MARK: Clé

    func testEnableThenJoin() throws {
        XCTAssertEqual(try sync.state(), .off)
        XCTAssertNil(try sync.key())
        let common = try sync.enable(proposing: randomBytes(32))
        XCTAssertEqual(common.count, 32)
        XCTAssertEqual(try sync.state(), .on)
        // Un autre appareil rejoint : il reçoit la clé commune, la sienne ne sert pas.
        XCTAssertEqual(try sync.enable(proposing: randomBytes(32)), common)
        XCTAssertEqual(try sync.key(), common)
    }

    /// Des éléments arrivés avant leur clé : une clé neuve remplacerait celle du compte.
    func testNoNewKeyWhileTheCommonOneIsOnItsWay() throws {
        items.items["a"] = Data([1])
        XCTAssertEqual(try sync.state(), .keyPending)
        XCTAssertThrowsError(try sync.enable(proposing: randomBytes(32))) { XCTAssertEqual($0 as? CloudSyncError, .keyPending) }
        XCTAssertTrue(keys.items.isEmpty)
        try sync.eraseAll()
        XCTAssertNoThrow(try sync.enable(proposing: randomBytes(32)))
    }

    func testDamagedKeyIsNeverReplaced() throws {
        keys.items[CloudSync.keyAccount] = Data([1, 2])
        XCTAssertEqual(try sync.state(), .on)
        XCTAssertThrowsError(try sync.key()) { XCTAssertEqual($0 as? CloudSyncError, .damagedKey) }
        XCTAssertThrowsError(try sync.enable(proposing: randomBytes(32))) { XCTAssertEqual($0 as? CloudSyncError, .damagedKey) }
        XCTAssertEqual(keys.items[CloudSync.keyAccount], Data([1, 2]))
        keys.items = [:]
        XCTAssertThrowsError(try sync.enable(proposing: [1])) { XCTAssertEqual($0 as? CloudSyncError, .invalidKey) }
    }

    // MARK: Éléments

    func testItems() throws {
        XCTAssertEqual(try sync.all(), [])
        try sync.write([item("b", 2), item("a", 1), item("c", 3)])
        XCTAssertEqual(try sync.all(), [item("a", 1), item("b", 2), item("c", 3)])
        // Seul ce qui change est écrit.
        let before = items.writes
        try sync.write([item("a", 1), item("b", 9)])
        XCTAssertEqual(items.writes, before + 1)
        try sync.remove(["a", "inconnu"])
        XCTAssertEqual(try sync.all(), [item("b", 9), item("c", 3)])
    }

    func testReadErrorIsNeverEmpty() throws {
        try sync.write([item("a", 1)])
        items.readsFail = true
        XCTAssertThrowsError(try sync.all())
        XCTAssertThrowsError(try sync.write([item("a", 2)]))
        XCTAssertThrowsError(try sync.state())
        XCTAssertThrowsError(try sync.enable(proposing: randomBytes(32)))
        items.readsFail = false
        keys.readsFail = true
        XCTAssertThrowsError(try sync.state())
        XCTAssertThrowsError(try sync.key())
        XCTAssertThrowsError(try sync.enable(proposing: randomBytes(32)))
        XCTAssertTrue(keys.items.isEmpty)
    }

    func testEraseAllInterruptedThenResumed() throws {
        _ = try sync.enable(proposing: randomBytes(32))
        try sync.write([item("a", 1), item("b", 2)])
        items.fuse.writesLeft = 0
        XCTAssertThrowsError(try sync.eraseAll())
        XCTAssertTrue(keys.items.isEmpty, "la clé est partie en premier")
        items.fuse.writesLeft = nil
        try sync.eraseAll()
        XCTAssertEqual(try sync.state(), .off)
        try sync.eraseAll()
    }

    // MARK: KeyForge 1

    func testLegacyVault() throws {
        let vault = MemoryKeychain(), key = MemoryKeychain()
        let legacy = LegacyCloudVault(vault: vault, key: key)
        XCTAssertTrue(try legacy.sources().isAbsent)
        key.items["icloud"] = Data([77, 78])
        XCTAssertFalse(try legacy.sources().isAbsent)
        XCTAssertFalse(try legacy.sources().isComplete)
        vault.items["icloud"] = Data([1])
        // Les réglages et le coffre de cet appareil portent d'autres noms : ils restent.
        vault.items["vault"] = Data([2])
        key.items["brocolis"] = Data([3])
        let sources = try legacy.sources()
        XCTAssertTrue(sources.isComplete)
        XCTAssertEqual(sources, LegacyCloudVault.Sources(vault: Data([1]), key: [77, 78]))
        XCTAssertFalse("\(sources) \(String(reflecting: sources))".contains("77"))
        XCTAssertEqual(vault.writes + key.writes, 0)

        vault.readsFail = true
        XCTAssertThrowsError(try legacy.sources())
        vault.readsFail = false
        try legacy.erase()
        XCTAssertTrue(try legacy.sources().isAbsent)
        XCTAssertEqual(vault.items, ["vault": Data([2])])
        XCTAssertEqual(key.items, ["brocolis": Data([3])])
    }

    /// Les noms sous lesquels KeyForge 1 a rangé la copie du compte : ils ne changent plus.
    func testLegacyNames() {
        XCTAssertEqual(LegacyCloudVault.vaultService, "com.maxlestage.KeyForge.vault")
        XCTAssertEqual(LegacyCloudVault.keyService, "com.maxlestage.KeyForge.vault-key")
        XCTAssertEqual(LegacyCloudVault.account, "icloud")
    }

    // MARK: Vrai trousseau

    func testDeviceKeychain() throws {
        let sync = CloudSync(items: try deviceKeychain("sync"), keys: try deviceKeychain("sync-key"))
        let key = try sync.enable(proposing: randomBytes(32))
        XCTAssertEqual(try sync.key(), key)
        let many = (0..<120).map {
            CloudSync.Item(name: String(format: "%04d", $0), data: Data(randomBytes(300)))
        }
        try sync.write(many)
        XCTAssertEqual(try sync.all(), many)
        try sync.remove(many.prefix(20).map(\.name))
        XCTAssertEqual(try sync.all(), Array(many.dropFirst(20)))
        try sync.eraseAll()
        XCTAssertEqual(try sync.state(), .off)
        XCTAssertEqual(try sync.all(), [])
    }
}
