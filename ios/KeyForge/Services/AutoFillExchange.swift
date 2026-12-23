import Foundation

// Ce que l'app et son extension s'échangent, dans le groupe partagé du trousseau (contrat, § 7).
//
// L'app écrit l'instantané et efface les dépôts versés ; l'extension lit l'instantané et ajoute
// des dépôts, un par élément. Aucun élément n'est donc écrit des deux côtés. Tout est scellé par
// la clé de remplissage (`KeyRing.autofillKeys`) : ici ne passent que des octets opaques.

/// Un dépôt de l'extension : ses octets sont liés à son identifiant.
struct AutoFillDeposit: Equatable, Sendable {
    var id: UUID
    var data: Data
}

enum AutoFillExchangeError: LocalizedError, Equatable {
    case depositExists

    var errorDescription: String? {
        switch self {
        case .depositExists: "Un autre enregistrement porte déjà ce nom\u{A0}: il n'a pas été remplacé."
        }
    }
}

struct AutoFillExchange: Sendable {
    static let service = "com.maxlestage.KeyForge.autofill"
    static let snapshotAccount = "snapshot"
    private static let depositPrefix = "deposit."

    var items: any KeychainAccess = KeychainItems(service: service)

    // MARK: Instantané

    /// `nil` : l'app n'en a pas encore écrit.
    func snapshot() throws -> Data? {
        try items.read(Self.snapshotAccount)
    }

    /// L'app seulement.
    func writeSnapshot(_ data: Data) throws {
        try items.store(data, in: Self.snapshotAccount)
    }

    // MARK: Mettre de côté

    /// Garde l'instantané d'un coffre mis de côté, sous le nom de ce coffre, avant que celui du coffre qui
    /// le remplace ne l'écrase : c'est peut-être la dernière copie lisible de ses mots de passe.
    func keepAside(as id: UUID = UUID()) throws {
        let account = Self.snapshotAccount + Self.asideMark + id.uuidString
        guard let snapshot = try snapshot(), try items.read(account) == nil else { return }
        try items.store(snapshot, in: account)
    }

    func hasAside() throws -> Bool { try !asideIDs().isEmpty }

    /// Les coffres mis de côté dont l'instantané est gardé.
    func asideIDs() throws -> Set<UUID> { Set(try aside().compactMap(\.id)) }

    /// Efface les instantanés mis de côté, avec leur coffre, à la demande de l'utilisateur.
    func eraseAside() throws {
        for (account, _) in try aside() { try items.delete(account) }
    }

    /// Efface celui de ce coffre.
    func eraseAside(_ id: UUID) throws {
        for (account, found) in try aside() where found == id { try items.delete(account) }
    }

    private func aside() throws -> [(account: String, id: UUID?)] {
        let mark = Self.snapshotAccount + Self.asideMark
        return try items.accounts().filter { $0.hasPrefix(mark) }
            .map { ($0, UUID(uuidString: String($0.dropFirst(mark.count)))) }
    }

    private static let asideMark = ".aside-"

    // MARK: Dépôts

    /// Les identifiants des dépôts présents, triés. Un élément au nom inconnu est laissé là.
    func depositIDs() throws -> [UUID] {
        try items.accounts().compactMap { account in
            guard account.hasPrefix(Self.depositPrefix) else { return nil }
            let name = String(account.dropFirst(Self.depositPrefix.count))
            // Un seul nom possible par identifiant : celui que cette app écrit.
            return UUID(uuidString: name).flatMap { Self.account($0) == account ? $0 : nil }
        }
    }

    func deposit(_ id: UUID) throws -> AutoFillDeposit? {
        try items.read(Self.account(id)).map { AutoFillDeposit(id: id, data: $0) }
    }

    func deposits() throws -> [AutoFillDeposit] {
        try depositIDs().compactMap(deposit)
    }

    /// Ajoute un dépôt et le relit : l'extension n'annonce un enregistrement qu'ensuite. Rangé
    /// deux fois, il ne change rien ; un dépôt différent du même nom n'est jamais remplacé.
    func add(_ deposit: AutoFillDeposit) throws {
        let isNew = try items.insert(deposit.data, as: Self.account(deposit.id))
        guard try self.deposit(deposit.id) == deposit else {
            throw isNew ? KeychainItemsError.notReadBack : AutoFillExchangeError.depositExists
        }
    }

    /// Efface ces dépôts, et eux seuls. À appeler une fois versés dans le coffre **et** le nouvel
    /// instantané écrit.
    func remove(_ ids: [UUID]) throws {
        for id in ids { try items.delete(Self.account(id)) }
    }

    /// Efface l'instantané et tous les dépôts, versés ou non (coffre effacé).
    func erase() throws {
        try items.deleteAll()
    }

    /// En minuscules, comme les identifiants du cœur.
    private static func account(_ id: UUID) -> String {
        depositPrefix + id.uuidString.lowercased()
    }
}
