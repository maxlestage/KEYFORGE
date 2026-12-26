import Foundation
import XCTest
@testable import KeyForge

// Des appareils simulés pour les tests de `Session/` : un vrai cœur, un vrai dossier, un trousseau
// en mémoire, et un compte iCloud que plusieurs appareils partagent.

/// L'app tuée avant son n-ième geste sur le trousseau, le disque ou le cœur : plus rien n'a lieu
/// ensuite, pas même le ménage.
final class Cut: @unchecked Sendable {
    struct Killed: Error {}

    private(set) var count = 0
    private var limit: Int?
    private var failure: Int?
    private var isDead = false
    private let gate = NSLock()

    /// Retient l'app à son prochain geste, jusqu'à `release`, depuis le même fil : le reste s'enchaîne alors
    /// dans un ordre connu.
    func hold() { gate.lock() }
    func release() { gate.unlock() }

    /// Un nouveau lancement, tué après `limit` gestes, ou dont un seul geste échoue.
    func launch(killedAfter limit: Int? = nil, failingAt failure: Int? = nil) {
        (count, self.limit, self.failure, isDead) = (0, limit, failure, false)
    }

    func tick() throws {
        gate.withLock {}
        if let limit, count >= limit { isDead = true }
        if let failure, count == failure {
            self.failure = nil
            throw Killed()
        }
        if isDead { throw Killed() }
        count += 1
    }
}

/// Une enclave simulée : elle refuse ce qu'une autre a enveloppé.
struct FakeProtector: KeyProtector {
    var chip: UInt8 = 0x5A

    func wrap(_ key: [UInt8]) throws -> Data {
        Data([chip]) + Data(randomBytes(8)) + Data(key.map { $0 ^ chip })
    }

    func unwrap(_ data: Data) throws -> [UInt8] {
        guard data.first == chip else { throw VaultEnclaveError.refused }
        return data.dropFirst(9).map { $0 ^ chip }
    }
}

final class FakeOwner: OwnerAuthentication, @unchecked Sendable {
    var canProtectKeys = true
    var accepts = true
    private(set) var requests = 0

    func authenticate(reason: String) async -> (any KeyProtector)? {
        requests += 1
        return accepts ? FakeProtector() : nil
    }
}

/// Les notifications d'un appareil simulé.
actor FakeReminders: ReminderCenter {
    private var answer: ReminderPermission
    /// Ce que l'utilisateur répond à la question d'iOS.
    private let accepts: Bool
    private(set) var plan: [PlannedReminder] = []
    private(set) var requests = 0
    private(set) var replacements = 0

    init(_ answer: ReminderPermission = .unasked, accepts: Bool = true) { (self.answer, self.accepts) = (answer, accepts) }

    func permission() async -> ReminderPermission { answer }

    func requestPermission() async -> Bool {
        requests += 1
        answer = accepts ? .granted : .refused
        return accepts
    }

    func replaceAll(with plan: [PlannedReminder]) async {
        self.plan = plan
        replacements += 1
    }
}

final class FakeSuggestions: SuggestionList, @unchecked Sendable {
    private(set) var identities: [AutofillIdentity] = []
    private(set) var updates = 0

    func replace(with identities: [AutofillIdentity]) {
        self.identities = identities
        updates += 1
    }

    func clear() { identities = [] }
}

/// Le trousseau iCloud d'un compte Apple.
final class FakeAccount: @unchecked Sendable {
    let items: MemoryKeychain, key: MemoryKeychain
    let oldVault: MemoryKeychain, oldKey: MemoryKeychain, oldSettings: MemoryKeychain

    init(fuse: MemoryKeychain.Fuse = MemoryKeychain.Fuse()) {
        func keychain() -> MemoryKeychain { MemoryKeychain(fuse: fuse) }
        (items, key) = (keychain(), keychain())
        (oldVault, oldKey, oldSettings) = (keychain(), keychain(), keychain())
    }
}

/// Un iPhone : son trousseau, son dossier, ses réglages. Ils survivent à l'app tuée.
final class FakeDevice: @unchecked Sendable {
    let cut = Cut()
    let fuse = MemoryKeychain.Fuse()
    let own: MemoryKeychain, shared: MemoryKeychain, exchange: MemoryKeychain
    let oldVault: MemoryKeychain, oldKeys: MemoryKeychain, oldIdentity: MemoryKeychain
    let account: FakeAccount
    let folder: VaultFolder
    let defaults: UserDefaults
    let suggestions = FakeSuggestions()
    private let suite = "keyforge.tests." + UUID().uuidString

    init(_ test: XCTestCase, account: FakeAccount? = nil) throws {
        let fuse = fuse
        func keychain() -> MemoryKeychain { MemoryKeychain(fuse: fuse) }
        (own, shared, exchange) = (keychain(), keychain(), keychain())
        (oldVault, oldKeys, oldIdentity) = (keychain(), keychain(), keychain())
        self.account = account ?? FakeAccount(fuse: fuse)
        let parent = FileManager.default.temporaryDirectory.appendingPathComponent(suite, isDirectory: true)
        try FileManager.default.createDirectory(at: parent, withIntermediateDirectories: true)
        var folder = VaultFolder(url: parent.appendingPathComponent("KeyForge", isDirectory: true))
        folder.secure = { _ in }
        self.folder = folder
        defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        fuse.beforeCall = { [cut] in try cut.tick() }
        test.addTeardownBlock { [suite] in
            try? FileManager.default.removeItem(at: parent)
            UserDefaults().removePersistentDomain(forName: suite)
        }
    }

    var ring: KeyRing { KeyRing(own: own, shared: shared) }
    var autofill: AutoFillExchange { AutoFillExchange(items: exchange) }

    /// L'app supprimée, puis réinstallée : son dossier et ses réglages sont partis, le trousseau reste.
    func reinstall() throws {
        cut.launch()
        let parent = folder.url.deletingLastPathComponent()
        for name in try FileManager.default.contentsOfDirectory(atPath: parent.path) {
            try FileManager.default.removeItem(at: parent.appendingPathComponent(name))
        }
        for key in defaults.dictionaryRepresentation().keys { defaults.removeObject(forKey: key) }
        suggestions.clear()
    }

    /// Les services d'un nouveau lancement.
    func services() -> VaultKeeper.Services {
        var old = KeyForge1Store()
        old.vault = oldVault
        old.keys = oldKeys
        old.identity = oldIdentity
        old.cloud = LegacyCloudVault(vault: account.oldVault, key: account.oldKey)
        old.cloudSettings = account.oldSettings
        old.defaults = defaults
        return VaultKeeper.Services(
            ring: ring, folder: { [folder] in folder }, exchange: autofill,
            cloud: CloudSync(items: account.items, keys: account.key), old: old, suggestions: suggestions,
            launch: UUID(), gate: { [cut] in try cut.tick() }
        )
    }

    /// Un nouveau lancement de l'app, tué après `limit` gestes, ou dont un seul geste échoue.
    func launch(killedAfter limit: Int? = nil, failingAt failure: Int? = nil) -> VaultKeeper {
        cut.launch(killedAfter: limit, failingAt: failure)
        return VaultKeeper(services())
    }

    @MainActor
    func store(
        _ owner: FakeOwner = FakeOwner(), reminders: any ReminderCenter = NoReminders()
    ) -> (VaultStore, AppSettings) {
        cut.launch()
        let settings = AppSettings(defaults: defaults)
        let store = VaultStore(
            settings: settings, services: services(), owner: owner, reminders: reminders, groupingDelay: .milliseconds(20)
        )
        return (store, settings)
    }

    // MARK: KeyForge 1

    func installKeyForge1(_ vault: String, sealed: Bool = true, key: [UInt8]? = nil, wrapped: Bool = false) throws {
        oldVault.items["vault"] = try Vectors.data(vault)
        guard sealed else { return }
        let key = try key ?? Vectors.key("vaultKeyHex")
        if wrapped {
            oldKeys.items["enclave"] = try FakeProtector().wrap(key)
        } else {
            oldKeys.items["brocolis"] = Data(key)
        }
    }

    /// KeyForge 1 synchronisait ce compte.
    func installKeyForge1Cloud(_ vault: String, key: String = "cloudKeyHex") throws {
        account.oldVault.items["icloud"] = try Vectors.data(vault)
        account.oldKey.items["icloud"] = Data(try Vectors.key(key))
    }

    func installIdentity() throws {
        oldIdentity.items["device"] = try Vectors.data("device.json")
    }
}

extension OwnerGrant {
    /// Face ID vient de réussir, verrouillage biométrique actif.
    static var owner: OwnerGrant { OwnerGrant(protector: FakeProtector(), wrapsKeys: true) }
}

extension VaultKeeper {
    /// Tout un lancement : ouvrir, tout ranger, fermer.
    func runOnce(_ request: OpeningRequest = .unlock, with grant: OwnerGrant = .none) throws {
        try open(request, with: grant)
        _ = settle()
        close()
    }

    func titles() throws -> [String] {
        try use(.none) { try $0.titles() }
    }

    @discardableResult
    func add(_ title: String, password: String = "secret", site: String = "exemple.fr") throws -> UUID {
        try use(.entries) { session in
            let login = Login(username: "ada", password: SecretString(password), urls: [site])
            let item = newItem(vault: try session.vaults()[0].id, title: title, payload: .login(login))
            _ = try session.saveItem(item: item)
            return item.id
        }
    }
}

extension KeyForgeSession {
    func titles() throws -> [String] {
        try items(query: ItemQuery(filter: ItemFilter(state: .active), sort: .title)).map(\.title).sorted()
    }

    func password(_ id: UUID) throws -> String? {
        guard case .login(let login) = try item(id: id).payload else { return nil }
        return login.password.value
    }
}

/// Les coffres écrits par le vrai code de KeyForge 1 (`vectors/legacy`).
enum Vectors {
    struct Entry: Decodable {
        var id: UUID
        var title: String, username: String, password: String
        var favorite: Bool
    }

    private static var folder: URL {
        if let path = ProcessInfo.processInfo.environment["KEYFORGE_VECTORS"] {
            return URL(fileURLWithPath: path).appendingPathComponent("legacy")
        }
        // Le simulateur lit le disque du Mac qui a compilé.
        return URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("vectors/legacy")
    }

    static func data(_ name: String) throws -> Data {
        let file = folder.appendingPathComponent(name)
        guard FileManager.default.isReadableFile(atPath: file.path) else {
            throw XCTSkip("Vecteurs de KeyForge 1 hors de portée sur ce banc d'essai")
        }
        return try Data(contentsOf: file)
    }

    static func key(_ name: String) throws -> [UInt8] {
        let secrets = try JSONDecoder().decode([String: String].self, from: data("secrets.json"))
        let hex = Array(try XCTUnwrap(secrets[name]))
        return stride(from: 0, to: hex.count, by: 2).compactMap { UInt8(String(hex[$0...$0 + 1]), radix: 16) }
    }

    static func expected(_ name: String) throws -> [Entry] {
        try JSONDecoder().decode([Entry].self, from: data(name + ".expected.json"))
    }

    /// Chaque entrée de KeyForge 1 est là, mot de passe compris.
    static func check(
        _ name: String, in keeper: VaultKeeper, file: StaticString = #filePath, line: UInt = #line
    ) throws {
        let expected = try expected(name)
        XCTAssertFalse(expected.isEmpty, file: file, line: line)
        try keeper.use(.none) { session in
            for entry in expected {
                let item = try session.item(id: entry.id)
                XCTAssertEqual(try session.password(entry.id) ?? "", entry.password, file: file, line: line)
                XCTAssertEqual(item.favorite, entry.favorite, file: file, line: line)
                XCTAssertNil(item.trashedAt, file: file, line: line)
            }
        }
    }
}

/// Attend qu'une condition devienne vraie, trente secondes au plus.
@MainActor
func eventually(
    _ what: String, file: StaticString = #filePath, line: UInt = #line, _ condition: @MainActor () async -> Bool
) async {
    // Large : un simulateur qui démarre peut mettre dix secondes à faire ce qui en prend une.
    let limit = ContinuousClock.now + .seconds(30)
    repeat {
        if await condition() { return }
        try? await Task.sleep(for: .milliseconds(10))
    } while ContinuousClock.now < limit
    XCTFail("Jamais arrivé : \(what)", file: file, line: line)
}
