import Foundation
import Security

// L'accès au trousseau des services de KeyForge 2 : des octets rangés sous un nom, dans un
// service. Un protocole, pour que les tests s'en passent.

/// Des éléments du trousseau d'un même service, désignés par leur compte.
///
/// Une erreur n'est jamais rendue comme une absence : `nil` et `[]` veulent dire que le
/// trousseau a répondu, et qu'il n'y a rien.
protocol KeychainAccess: Sendable {
    func read(_ account: String) throws -> Data?
    /// Crée l'élément, ou en remplace le contenu d'un seul geste (jamais effacé puis recréé).
    func write(_ data: Data, to account: String) throws
    /// Crée l'élément. Faux s'il existe déjà : il n'est alors pas touché.
    func insert(_ data: Data, as account: String) throws -> Bool
    /// Effacer ce qui n'existe pas n'est pas une erreur.
    func delete(_ account: String) throws
    /// Les comptes présents, triés. Aucun contenu n'est lu.
    func accounts() throws -> [String]
    /// Efface tous les éléments du service.
    func deleteAll() throws
}

extension KeychainAccess {
    /// Écrit, puis relit : ce qui n'a pas été relu n'est pas rangé.
    func store(_ data: Data, in account: String) throws {
        try write(data, to: account)
        guard try read(account) == data else { throw KeychainItemsError.notReadBack }
    }
}

enum KeychainItemsError: LocalizedError, Equatable {
    case notReadBack
    /// Le trousseau a refusé.
    case status(OSStatus)

    var errorDescription: String? {
        switch self {
        case .notReadBack:
            "Le trousseau n'a pas rendu ce qui vient d'y être rangé."
        case .status(let status):
            "Erreur du trousseau\u{A0}: \(SecCopyErrorMessageString(status, nil) as String? ?? "code \(status)")"
        }
    }
}

/// Les éléments d'un service, dans le vrai trousseau. Par défaut, ils ne quittent jamais cet
/// appareil et ne se lisent que déverrouillé.
struct KeychainItems: KeychainAccess {
    enum Group: Sendable {
        /// Écrit dans le groupe partagé avec l'extension, le premier des `keychain-access-groups`.
        case standard
        /// Le groupe propre à l'app, que l'extension ne peut pas lire.
        case own
    }

    var service: String
    var group = Group.standard
    var accessibility = kSecAttrAccessibleWhenUnlockedThisDeviceOnly as String
    /// Attributs ajoutés à chaque requête.
    var flags: [String: Bool] = [:]

    func read(_ account: String) throws -> Data? {
        var query = try query(account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        try Self.check(status)
        guard let data = result as? Data else { throw Self.error(errSecDecode) }
        return data
    }

    func write(_ data: Data, to account: String) throws {
        let query = try query(account)
        let update = { SecItemUpdate(query as CFDictionary, contents(data) as CFDictionary) }
        var status = update()
        if status == errSecItemNotFound {
            if try insert(data, as: account) { return }
            // Arrivé entre-temps, d'un autre appareil par exemple.
            status = update()
        }
        try Self.check(status)
    }

    func insert(_ data: Data, as account: String) throws -> Bool {
        let item = try query(account).merging(contents(data)) { _, new in new }
        let status = SecItemAdd(item as CFDictionary, nil)
        if status == errSecDuplicateItem { return false }
        try Self.check(status)
        return true
    }

    private func contents(_ data: Data) -> [String: Any] {
        [kSecValueData as String: data, kSecAttrAccessible as String: accessibility]
    }

    func delete(_ account: String) throws {
        try delete(query(account))
    }

    func deleteAll() throws {
        try delete(query(nil))
    }

    func accounts() throws -> [String] {
        var query = try query(nil)
        query[kSecReturnAttributes as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitAll
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return [] }
        try Self.check(status)
        guard let found = result as? [[String: Any]] else { throw Self.error(errSecDecode) }
        return Set(found.compactMap { $0[kSecAttrAccount as String] as? String }).sorted()
    }

    private func query(_ account: String?) throws -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
        ]
        if let account { query[kSecAttrAccount as String] = account }
        for (name, value) in flags { query[name] = value }
        if group == .own, let name = try OwnGroup.shared.name() {
            query[kSecAttrAccessGroup as String] = name
        }
        return query
    }

    private func delete(_ query: [String: Any]) throws {
        let status = SecItemDelete(query as CFDictionary)
        if status != errSecItemNotFound { try Self.check(status) }
    }

    fileprivate static func check(_ status: OSStatus) throws {
        guard status == errSecSuccess else { throw error(status) }
    }

    fileprivate static func error(_ status: OSStatus) -> any Error {
        KeychainItemsError.status(status)
    }
}

/// Le nom complet du groupe propre à l'app, préfixe de l'équipe compris.
///
/// Ne pas le connaître est une erreur, et non une raison d'écrire ailleurs : sans groupe nommé,
/// une clé maîtresse irait dans le groupe partagé avec l'extension.
private final class OwnGroup: @unchecked Sendable {
    static let shared = OwnGroup()

    private static let sharedSuffix = ".com.maxlestage.KeyForge.shared"
    private let lock = NSLock()
    private var standard: String?

    /// `nil` sans droits de groupe (simulateur sans signature) : il n'y a alors qu'un groupe.
    func name() throws -> String? {
        lock.lock()
        defer { lock.unlock() }
        let standard = try self.standard ?? Self.findStandard()
        self.standard = standard
        guard standard.hasSuffix(Self.sharedSuffix) else { return nil }
        return String(standard.dropLast(".shared".count))
    }

    /// Le groupe où va un élément qui n'en nomme pas, trouvé avec un élément jetable.
    private static func findStandard() throws -> String {
        let probe: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "com.maxlestage.KeyForge.probe",
            kSecAttrAccount as String: UUID().uuidString,
        ]
        var add = probe
        add[kSecValueData as String] = Data()
        add[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        add[kSecReturnAttributes as String] = true
        var result: AnyObject?
        try KeychainItems.check(SecItemAdd(add as CFDictionary, &result))
        SecItemDelete(probe as CFDictionary)
        guard let attributes = result as? [String: Any],
              let group = attributes[kSecAttrAccessGroup as String] as? String
        else { throw KeychainItems.error(errSecDecode) }
        return group
    }
}
