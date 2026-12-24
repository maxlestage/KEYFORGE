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
    ///
    /// Les dépôts pas encore versés le suivent : ils ne s'ouvrent que sous la même clé. Interrompu, se
    /// rappelle avec le même nom (`asideID(holding:)`) : ce qui est déjà gardé ne change plus.
    func keepAside(as id: UUID = UUID(), _ note: CopyNote? = nil) throws {
        let account = Self.snapshotAccount + Self.asideMark + id.uuidString
        guard let snapshot = try snapshot() else { return }
        // L'instantané d'abord : c'est lui qui fait retrouver ce nom.
        if try items.read(account) == nil {
            try items.store(snapshot, in: account)
        } else if try items.read(account) != snapshot {
            return
        }
        for deposit in try deposits() {
            let kept = Self.account(deposit.id, aside: id)
            if try items.read(kept) == nil { try items.store(deposit.data, in: kept) }
        }
        // Au mieux : sans cette note, l'écran dit seulement moins de choses.
        if let note, let data = try? JSONEncoder().encode(note) { _ = try? items.insert(data, as: Self.noteAccount(id)) }
    }

    /// Ce que KeyForge note d'un instantané gardé. Sans secret.
    struct CopyNote: Codable, Equatable, Sendable {
        var date: Date
        /// Vrai si l'app avait été supprimée, puis réinstallée.
        var isReinstall: Bool
    }

    func note(_ id: UUID) throws -> CopyNote? {
        try items.read(Self.noteAccount(id)).flatMap { try? JSONDecoder().decode(CopyNote.self, from: $0) }
    }

    /// Sous quel nom cet instantané est déjà gardé : une mise de côté interrompue reprend le sien. Deux
    /// instantanés ne sont jamais les mêmes octets.
    func asideID(holding snapshot: Data) throws -> UUID? {
        for (account, id) in try aside() where try items.read(account) == snapshot { return id }
        return nil
    }

    /// L'instantané gardé sous ce nom.
    func asideSnapshot(_ id: UUID) throws -> Data? {
        try items.read(Self.snapshotAccount + Self.asideMark + id.uuidString)
    }

    /// Les dépôts gardés avec lui.
    func asideDeposits(_ id: UUID) throws -> [AutoFillDeposit] {
        let mark = Self.depositMark(id)
        return try items.accounts().compactMap { account in
            guard account.hasPrefix(mark), let deposit = UUID(uuidString: String(account.dropFirst(mark.count))) else { return nil }
            return try items.read(account).map { AutoFillDeposit(id: deposit, data: $0) }
        }
    }

    /// Efface l'instantané et les dépôts en place dont une copie identique est gardée sous ce nom, et eux
    /// seuls. L'instantané en dernier : tant qu'il est là, une app tuée retrouve le même nom.
    func removeKept(_ id: UUID) throws {
        for deposit in try asideDeposits(id) where try self.deposit(deposit.id) == deposit { try remove([deposit.id]) }
        if let snapshot = try snapshot(), try asideSnapshot(id) == snapshot { try items.delete(Self.snapshotAccount) }
    }

    /// Efface ces dépôts gardés sous ce nom, une fois versés dans le coffre et le nouvel instantané écrit.
    func removeAside(_ deposits: [UUID], of id: UUID) throws {
        for deposit in deposits { try items.delete(Self.account(deposit, aside: id)) }
    }

    /// Le coffre de ce nom revient en place : les dépôts gardés avec lui sont de nouveau à verser.
    func bringBackDeposits(_ id: UUID) throws {
        for deposit in try asideDeposits(id) { try items.store(deposit.data, in: Self.account(deposit.id)) }
    }

    func hasAside() throws -> Bool { try !asideIDs().isEmpty }

    /// Les coffres mis de côté dont l'instantané est gardé.
    func asideIDs() throws -> Set<UUID> { Set(try aside().compactMap(\.id)) }

    /// Efface les instantanés mis de côté, avec leur coffre, à la demande de l'utilisateur.
    func eraseAside() throws {
        for account in try items.accounts() where account.hasPrefix(Self.depositPrefix + Self.asideName) {
            try items.delete(account)
        }
        for account in try items.accounts() where account.hasPrefix(Self.notePrefix) { try items.delete(account) }
        for (account, _) in try aside() { try items.delete(account) }
    }

    /// Efface celui de ce coffre, ses dépôts avant lui : coupé, l'effacement se voit encore, et se refait.
    func eraseAside(_ id: UUID) throws {
        try removeAside(asideDeposits(id).map(\.id), of: id)
        try items.delete(Self.noteAccount(id))
        for (account, found) in try aside() where found == id { try items.delete(account) }
    }

    private func aside() throws -> [(account: String, id: UUID?)] {
        let mark = Self.snapshotAccount + Self.asideMark
        return try items.accounts().filter { $0.hasPrefix(mark) }
            .map { ($0, UUID(uuidString: String($0.dropFirst(mark.count)))) }
    }

    private static let asideName = "aside-"
    private static let asideMark = "." + asideName
    private static let notePrefix = "note" + asideMark

    private static func noteAccount(_ id: UUID) -> String { notePrefix + id.uuidString }

    /// L'extension ne le lit pas : le reste du nom n'est pas un identifiant.
    private static func depositMark(_ id: UUID) -> String { depositPrefix + asideName + id.uuidString + "." }

    private static func account(_ deposit: UUID, aside id: UUID) -> String {
        depositMark(id) + deposit.uuidString.lowercased()
    }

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
