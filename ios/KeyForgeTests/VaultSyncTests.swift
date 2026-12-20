import XCTest
@testable import KeyForge

/// La synchronisation du coffre entre appareils : la fusion (pure), le format, puis deux
/// « appareils » qui partagent le même trousseau iCloud, quand le banc d'essai fournit
/// un trousseau.
final class VaultSyncTests: XCTestCase {
    private let t0 = Date(timeIntervalSinceReferenceDate: 800_000_000)
    private func at(_ seconds: TimeInterval) -> Date { t0.addingTimeInterval(seconds) }

    private func item(_ title: String, _ seconds: TimeInterval = 0) -> VaultItem {
        var item = VaultItem(title: title, password: title.lowercased())
        item.updatedAt = at(seconds)
        return item
    }

    // MARK: Fusion

    func testBothDevicesAddEntries() {
        let a = item("A"), b = item("B"), c = item("C")
        let phone = VaultContents(items: [a, b]), pad = VaultContents(items: [a, c])
        let merged = VaultMerge.merge(phone, pad, now: at(10))
        XCTAssertEqual(Set(merged.items.map(\.title)), ["A", "B", "C"])
        // Le même coffre, quel que soit l'appareil qui fusionne : rien à se renvoyer.
        XCTAssertEqual(VaultMerge.merge(pad, phone, now: at(10)), merged)
    }

    func testNewestChangeWins() {
        let a = item("A")
        var newer = a
        newer.password = "neuf"
        newer.updatedAt = at(5)
        XCTAssertEqual(VaultMerge.merge(VaultContents(items: [newer]), VaultContents(items: [a]), now: at(10)).items, [newer])
        XCTAssertEqual(VaultMerge.merge(VaultContents(items: [a]), VaultContents(items: [newer]), now: at(10)).items, [newer])
    }

    func testDeletionTravelsAndDoesNotComeBack() {
        let a = item("A"), b = item("B")
        var phone = VaultContents(items: [a, b])
        phone.remove(b.id, at: at(3))
        let merged = VaultMerge.merge(phone, VaultContents(items: [a, b]), now: at(10))
        XCTAssertEqual(merged.items, [a])
        XCTAssertEqual(merged.deleted[b.id.uuidString], at(3))
        // Un appareil resté hors ligne avec l'ancienne entrée ne la fait pas revenir.
        XCTAssertEqual(VaultMerge.merge(VaultContents(items: [a, b]), merged, now: at(11)).items, [a])
        // Modifiée après sa suppression, elle revient.
        var edited = b
        edited.updatedAt = at(7)
        XCTAssertTrue(VaultMerge.merge(merged, VaultContents(items: [edited]), now: at(12)).items.contains(edited))
    }

    func testOldTombstonesAreForgotten() {
        var contents = VaultContents(items: [])
        contents.remove(UUID(), at: at(0))
        XCTAssertEqual(VaultMerge.merge(contents, VaultContents(), now: at(1)).deleted.count, 1)
        XCTAssertTrue(VaultMerge.merge(contents, VaultContents(), now: at(VaultMerge.tombstoneLifetime + 1)).deleted.isEmpty)
    }

    func testFormatReadsOldVaults() throws {
        let items = [item("A"), item("B")]
        XCTAssertEqual(try VaultContents.decode(JSONEncoder().encode(items)), VaultContents(items: items))
        var contents = VaultContents(items: items)
        contents.remove(UUID(), at: at(1))
        XCTAssertEqual(try VaultContents.decode(JSONEncoder().encode(contents)), contents)
        // Scellé puis rouvert, avec les suppressions.
        let key = BrocolisHasard.bytes(32)
        let sealed = try VaultSeal.seal(contents, key: key, crypto: AppleCrypto.self)
        XCTAssertEqual(try VaultSeal.openContents(sealed, key: key, crypto: AppleCrypto.self), contents)
        XCTAssertEqual(try VaultSeal.open(sealed, key: key, crypto: AppleCrypto.self), items)
    }

    // MARK: Deux appareils, un trousseau iCloud

    /// Deux coffres locaux distincts (deux appareils) qui partagent les mêmes éléments
    /// « iCloud » de test.
    private func makeDevices() throws -> (BrocolisVault, BrocolisVault) {
        let cloud = UUID().uuidString
        func device(_ name: String) -> BrocolisVault {
            let id = name + "-" + cloud
            return BrocolisVault(
                vault: KeychainStore(service: "com.maxlestage.KeyForge.tests.vault", account: id),
                key: KeychainStore(service: "com.maxlestage.KeyForge.tests.vault-key", account: "brocolis-" + id),
                enclave: KeychainStore(service: "com.maxlestage.KeyForge.tests.vault-key", account: "enclave-" + id),
                enclaveUserPresence: false,
                syncVault: KeychainStore(service: "com.maxlestage.KeyForge.tests.vault", account: "icloud-" + cloud),
                syncKey: KeychainStore(service: "com.maxlestage.KeyForge.tests.vault-key", account: "icloud-" + cloud)
            )
        }
        let phone = device("phone"), pad = device("pad")
        addTeardownBlock {
            try? phone.erase()
            try? pad.erase()
        }
        do {
            try phone.save([])
        } catch {
            throw XCTSkip("Trousseau indisponible sur ce banc d'essai : \(error.localizedDescription)")
        }
        return (phone, pad)
    }

    func testTwoDevicesShareTheVault() throws {
        let (phone, pad) = try makeDevices()
        let a = item("A"), b = item("B")
        try phone.save([a])
        try pad.save([b])
        XCTAssertFalse(phone.isSyncEnabled())

        // L'iPhone active la synchronisation : sa clé devient la clé commune.
        let phoneKey = try XCTUnwrap(try phone.open(context: nil).key)
        try phone.enableSync(phone.open(context: nil))
        XCTAssertTrue(phone.isSyncEnabled())
        XCTAssertTrue(pad.isSyncEnabled(), "activée pour tout le compte")

        // L'iPad la rejoint à l'ouverture : il garde ses entrées et reçoit celles de l'iPhone.
        let padOpened = try pad.open(context: nil)
        XCTAssertEqual(Set(padOpened.items.map(\.title)), ["A", "B"])
        XCTAssertEqual(padOpened.key, phoneKey)
        XCTAssertEqual(try pad.key.load(), Data(phoneKey), "la clé commune est gardée sur l'appareil")
        XCTAssertEqual(Set(try phone.open(context: nil).items.map(\.title)), ["A", "B"])

        // Une suppression sur l'iPad disparaît aussi de l'iPhone.
        var contents = padOpened.contents
        contents.remove(a.id)
        try pad.save(contents, key: padOpened.key)
        XCTAssertEqual(try phone.open(context: nil).items.map(\.title), ["B"])

        // Synchronisation coupée : chacun garde son coffre, toujours lisible.
        try phone.disableSync()
        XCTAssertFalse(pad.isSyncEnabled())
        XCTAssertEqual(try pad.open(context: nil).items.map(\.title), ["B"])
        XCTAssertEqual(try phone.open(context: nil).items.map(\.title), ["B"])
    }

    /// Un ralliement interrompu (coffre déjà rescellé sous la clé commune, ancienne clé
    /// encore là) reste lisible et se termine à l'ouverture suivante.
    func testInterruptedJoinStaysReadable() throws {
        let (phone, pad) = try makeDevices()
        try phone.save([item("A")])
        try phone.enableSync(phone.open(context: nil))
        let common = try XCTUnwrap(try phone.open(context: nil).key)
        // L'iPad, avec sa propre clé, et son coffre déjà scellé sous la clé commune.
        try pad.key.save(Data(BrocolisHasard.bytes(32)))
        try pad.vault.save(VaultSeal.seal(VaultContents(items: [item("B")]), key: common, crypto: AppleCrypto.self))
        let opened = try pad.open(context: nil)
        XCTAssertEqual(Set(opened.items.map(\.title)), ["A", "B"])
        XCTAssertEqual(try pad.key.load(), Data(common))
    }

    func testErasingStopsSyncButOtherDevicesKeepTheirVault() throws {
        let (phone, pad) = try makeDevices()
        try phone.save([item("A")])
        try phone.enableSync(phone.open(context: nil))
        XCTAssertEqual(try pad.open(context: nil).items.map(\.title), ["A"])
        try phone.erase()
        XCTAssertFalse(pad.isSyncEnabled())
        XCTAssertEqual(try pad.open(context: nil).items.map(\.title), ["A"])
        XCTAssertEqual(try phone.open(context: nil).items, [])
    }

    // MARK: Réglages

    @MainActor
    func testSettingsSnapshotTravels() throws {
        let suiteA = "keyforge.tests.a." + UUID().uuidString, suiteB = "keyforge.tests.b." + UUID().uuidString
        let defaultsA = try XCTUnwrap(UserDefaults(suiteName: suiteA))
        let defaultsB = try XCTUnwrap(UserDefaults(suiteName: suiteB))
        addTeardownBlock {
            UserDefaults().removePersistentDomain(forName: suiteA)
            UserDefaults().removePersistentDomain(forName: suiteB)
        }
        let phone = AppSettings(defaults: defaultsA, cloud: nil)
        let pad = AppSettings(defaults: defaultsB, cloud: nil)
        phone.haptics = false
        phone.defaultMode = .gibberish
        phone.store(GibberishOptions(length: 40, unicode: false), key: AppSettings.Keys.gibberishOptions)
        phone.biometricLock = false

        XCTAssertTrue(pad.apply(phone.snapshot()))
        XCTAssertFalse(pad.haptics)
        XCTAssertEqual(pad.defaultMode, .gibberish)
        XCTAssertEqual(pad.load(GibberishOptions.self, key: AppSettings.Keys.gibberishOptions)?.length, 40)
        XCTAssertTrue(pad.biometricLock, "le verrouillage biométrique reste propre à chaque appareil")
        // Déjà à jour : rien à appliquer, et un instantané plus ancien est ignoré.
        XCTAssertFalse(pad.apply(phone.snapshot()))
        var older = phone.snapshot()
        older.changedAt = .distantPast
        older.values[AppSettings.Keys.haptics] = try PropertyListSerialization.data(fromPropertyList: true, format: .binary, options: 0)
        XCTAssertFalse(pad.apply(older))
        XCTAssertFalse(pad.haptics)
    }
}
