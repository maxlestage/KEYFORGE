import Foundation
import Security

// La synchronisation par le trousseau iCloud (contrat, § 11), côté stockage : des couples
// (nom opaque, octets scellés), un élément synchronisable par enregistrement, et la clé de
// synchronisation, à part. iOS les transporte, chiffrés de bout en bout par Apple. Fusionner,
// sceller et nommer est l'affaire du cœur.
//
// Les éléments sont dans le groupe propre à l'app : avec la clé de synchronisation, l'extension
// lirait tout le coffre.

enum CloudSyncError: LocalizedError, Equatable {
    case damagedKey
    case invalidKey
    case keyPending
    case notErased
    /// Ce qu'iCloud contient ne se lit pas entièrement ici : rien n'a été effacé.
    case unread(String)

    var errorDescription: String? {
        switch self {
        case .damagedKey:
            "La clé de synchronisation d'iCloud est abîmée ou vient d'une version plus récente de KeyForge."
        case .invalidKey:
            "La clé de synchronisation doit faire 256\u{A0}bits."
        case .keyPending:
            "Le trousseau iCloud contient déjà un coffre synchronisé, mais pas encore sa clé. Patientez quelques minutes, ou effacez la copie d'iCloud pour recommencer."
        case .notErased:
            "La copie d'iCloud n'a pas été entièrement effacée. Réessayez."
        case .unread(let reason):
            reason
        }
    }
}

struct CloudSync: Sendable {
    /// Un enregistrement scellé, sous son nom opaque.
    struct Item: Equatable, Sendable {
        var name: String
        var data: Data
    }

    enum State: Equatable, Sendable {
        case off
        /// La clé est là : active pour tout le compte.
        case on
        /// Des éléments sans leur clé : iCloud ne l'a pas encore apportée, ou un effacement a été
        /// interrompu. Créer une clé ici remplacerait celle des autres appareils.
        case keyPending
    }

    static let service = "com.maxlestage.KeyForge.sync"
    static let keyService = "com.maxlestage.KeyForge.sync-key"
    static let keyAccount = "icloud"
    static let keyLength = 32

    var items: any KeychainAccess = KeychainItems.synchronizable(service: service, group: .own)
    var keys: any KeychainAccess = KeychainItems.synchronizable(service: keyService, group: .own)

    // MARK: Clé

    func state() throws -> State {
        if try keys.read(Self.keyAccount) != nil { return .on }
        return try items.accounts().isEmpty ? .off : .keyPending
    }

    /// La clé commune du compte. `nil` : la synchronisation n'est pas active.
    func key() throws -> [UInt8]? {
        guard let data = try keys.read(Self.keyAccount) else { return nil }
        guard data.count == Self.keyLength else { throw CloudSyncError.damagedKey }
        return [UInt8](data)
    }

    /// Active la synchronisation pour tout le compte et rend la clé à employer : celle d'un autre
    /// appareil s'il l'a déjà activée, sinon `proposed`.
    ///
    /// `matchesItems` : le cœur a reconnu en `proposed` la clé des éléments déjà là (celle d'un
    /// compte qui synchronisait avec KeyForge 1). Sinon, des éléments sans clé font attendre.
    func enable(
        proposing proposed: [UInt8], matchesItems: Bool = false
    ) throws -> [UInt8] {
        guard proposed.count == Self.keyLength else { throw CloudSyncError.invalidKey }
        if let common = try key() { return common }
        guard try matchesItems || state() == .off else { throw CloudSyncError.keyPending }
        // Une clé arrivée entre-temps n'est pas remplacée : c'est elle qui est rendue.
        _ = try keys.insert(Data(proposed), as: Self.keyAccount)
        guard let common = try key() else { throw KeychainItemsError.notReadBack }
        return common
    }

    // MARK: Éléments

    /// Tout ce que le trousseau iCloud contient, trié par nom, y compris ce que cette version ne
    /// sait pas lire. La moindre erreur interrompt la lecture : une liste partielle ferait croire
    /// à des éléments disparus.
    ///
    /// Les noms d'abord, puis les octets un par un : aucune réponse du trousseau ne porte le
    /// coffre entier. À appeler hors du fil principal.
    func all() throws -> [Item] {
        try items.accounts().compactMap { name in
            // Effacé par un autre appareil entre les deux lectures.
            try items.read(name).map { Item(name: name, data: $0) }
        }
    }

    /// Écrit ces éléments. Un élément déjà identique n'est pas touché : il ne repart pas vers les
    /// autres appareils. En cas d'erreur, les précédents sont écrits ; recommencer suffit.
    func write(_ changed: [Item]) throws {
        for item in changed where try items.read(item.name) != item.data {
            try items.write(item.data, to: item.name)
        }
    }

    /// Efface ces éléments, et eux seuls.
    func remove(_ names: [String]) throws {
        for name in names { try items.delete(name) }
    }

    /// Coupe la synchronisation pour tout le compte et efface la copie d'iCloud. Chaque appareil
    /// garde son coffre. La clé part en premier : sans elle, les autres appareils cessent d'écrire
    /// et ce qui resterait est illisible. Interrompu, se rappelle.
    func eraseAll() throws {
        try keys.deleteAll()
        try items.deleteAll()
        guard try state() == .off else { throw CloudSyncError.notErased }
    }
}

/// Le coffre que KeyForge 1 partageait dans le trousseau iCloud (`syncVault` et `syncKey` de
/// `BrocolisVault`). Lu, effacé à la demande, jamais écrit : un autre appareil peut encore s'en
/// servir.
struct LegacyCloudVault: Sendable {
    /// Les deux éléments tels quels : le coffre scellé, sa clé. L'un peut arriver avant l'autre.
    struct Sources: Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
        var vault: Data?
        var key: [UInt8]?

        /// Rien : KeyForge 1 ne synchronise pas ce compte, ou plus.
        var isAbsent: Bool { vault == nil && key == nil }
        /// Les deux sont là : le coffre peut être relu et fusionné.
        var isComplete: Bool { vault != nil && key != nil }

        var description: String { "Sources(vault: \(vault != nil), key: \(key != nil))" }
        var debugDescription: String { description }
        var customMirror: Mirror { Mirror(self, children: []) }
    }

    static let vaultService = "com.maxlestage.KeyForge.vault"
    static let keyService = "com.maxlestage.KeyForge.vault-key"
    static let account = "icloud"

    var vault: any KeychainAccess = KeychainItems.synchronizable(service: vaultService, group: .standard)
    var key: any KeychainAccess = KeychainItems.synchronizable(service: keyService, group: .standard)

    func sources() throws -> Sources {
        Sources(vault: try vault.read(Self.account), key: try key.read(Self.account).map { [UInt8]($0) })
    }

    /// Efface l'ancienne copie pour tout le compte, à la demande de l'utilisateur, quand tous ses
    /// appareils sont à jour. La clé en premier : c'est elle qui dit à KeyForge 1 de synchroniser.
    func erase() throws {
        try key.delete(Self.account)
        try vault.delete(Self.account)
        guard try sources().isAbsent else { throw CloudSyncError.notErased }
    }
}

extension KeychainItems {
    /// Des éléments du trousseau iCloud. Ils ne peuvent pas être « cet appareil seulement ».
    static func synchronizable(service: String, group: Group) -> KeychainItems {
        KeychainItems(
            service: service, group: group, accessibility: kSecAttrAccessibleWhenUnlocked as String,
            flags: [kSecAttrSynchronizable as String: true]
        )
    }
}
