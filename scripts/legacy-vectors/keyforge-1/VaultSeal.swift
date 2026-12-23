import Foundation

/// Le coffre tel qu'il est rangé sur l'iPhone : du charabia au format Brocolis 🥦.
///
/// Les entrées (JSON) forment le premier message d'une session **v4 à clé partagée**
/// sous une clé de 256 bits propre au coffre : `[[BROCOLIS:v4:…]]` (en-tête chiffré,
/// AES-256-GCM, remplissage par blocs de 160 octets, clé ML-KEM-768 de cliquet), le
/// même format que la sauvegarde chiffrée et que les apps Brocolis. Un nouveau sceau,
/// avec une clé éphémère neuve, à chaque écriture.
///
/// Un coffre d'une version précédente (JSON en clair dans le trousseau) se lit toujours ;
/// il est scellé à la première écriture.
///
/// Le contenu scellé est `VaultContents` (les entrées et les suppressions, pour la
/// synchronisation) ; un coffre d'avant, simple liste d'entrées, se lit toujours.
enum VaultSeal {
    /// Vrai si les octets rangés sont un coffre scellé (et pas l'ancien JSON en clair).
    static func isSealed(_ data: Data) -> Bool {
        data.starts(with: Data(BrocolisV4.head.utf8))
    }

    static func seal(_ items: [VaultItem], key: [UInt8], crypto: BrocolisV4Crypto.Type) throws -> Data {
        try seal(VaultContents(items: items), key: key, crypto: crypto)
    }

    static func seal(_ contents: VaultContents, key: [UInt8], crypto: BrocolisV4Crypto.Type) throws -> Data {
        let json = try JSONEncoder().encode(contents)
        let token = try BrocolisV4.encryptPSK(String(decoding: json, as: UTF8.self), key: key, crypto: crypto)
        return Data(token.utf8)
    }

    /// Les entrées d'un coffre scellé (avec sa clé) ou en clair (ancien format).
    static func open(_ data: Data, key: [UInt8]?, crypto: BrocolisV4Crypto.Type) throws -> [VaultItem] {
        try openContents(data, key: key, crypto: crypto).items
    }

    /// Le contenu d'un coffre scellé (avec sa clé) ou en clair (ancien format).
    static func openContents(_ data: Data, key: [UInt8]?, crypto: BrocolisV4Crypto.Type) throws -> VaultContents {
        guard isSealed(data) else { return try VaultContents.decode(data) }
        guard let key else { throw VaultSealError.missingKey }
        let json: String
        do {
            json = try BrocolisV4.acceptPSK(String(decoding: data, as: UTF8.self), key: key, crypto: crypto)
        } catch {
            throw VaultSealError.unreadable
        }
        return try VaultContents.decode(Data(json.utf8))
    }
}

/// Ce que contient le coffre : les entrées, et la date de suppression de celles qu'on a
/// supprimées. Sans ces suppressions, une entrée supprimée sur l'iPhone reviendrait
/// depuis l'iPad à la synchronisation suivante.
struct VaultContents: Codable, Equatable, Sendable {
    var format = "keyforge-vault"
    var version = 2
    var items: [VaultItem]
    /// Identifiant de l'entrée (`uuidString`) → date de sa suppression.
    var deleted: [String: Date] = [:]

    init(items: [VaultItem] = [], deleted: [String: Date] = [:]) {
        self.items = items
        self.deleted = deleted
    }

    /// Le contenu (version 2) ou, pour un coffre d'avant, la simple liste des entrées.
    static func decode(_ data: Data) throws -> VaultContents {
        let decoder = JSONDecoder()
        if let contents = try? decoder.decode(VaultContents.self, from: data), contents.format == "keyforge-vault" {
            return contents
        }
        return VaultContents(items: try decoder.decode([VaultItem].self, from: data))
    }

    /// Supprime une entrée et s'en souvient, pour que les autres appareils la suppriment.
    mutating func remove(_ id: UUID, at date: Date = Date()) {
        items.removeAll { $0.id == id }
        deleted[id.uuidString] = date
    }
}

/// La fusion de deux versions du coffre (celle de cet appareil et celle d'iCloud).
///
/// Entrée par entrée, la plus récemment modifiée l'emporte ; une entrée supprimée après
/// sa dernière modification disparaît, une entrée modifiée après sa suppression revient.
/// Rien n'est perdu quand deux appareils ajoutent des entrées en même temps. Les traces
/// de suppression de plus d'un an sont oubliées.
enum VaultMerge {
    static let tombstoneLifetime: TimeInterval = 365 * 24 * 3600

    static func merge(_ local: VaultContents, _ remote: VaultContents, now: Date = Date()) -> VaultContents {
        var deleted = local.deleted
        for (id, date) in remote.deleted {
            deleted[id] = max(deleted[id] ?? date, date)
        }
        var newest: [UUID: VaultItem] = [:]
        var order: [UUID] = []
        for item in local.items + remote.items {
            if let known = newest[item.id] {
                if item.updatedAt > known.updatedAt { newest[item.id] = item }
            } else {
                newest[item.id] = item
                order.append(item.id)
            }
        }
        // Un ordre stable (création, puis identifiant) : deux appareils qui fusionnent les
        // mêmes versions obtiennent exactement le même coffre, sans se le renvoyer.
        let items = order.compactMap { id -> VaultItem? in
            guard let item = newest[id] else { return nil }
            if let removed = deleted[id.uuidString], removed >= item.updatedAt { return nil }
            return item
        }
        .sorted { ($0.createdAt, $0.id.uuidString) < ($1.createdAt, $1.id.uuidString) }
        let cutoff = now.addingTimeInterval(-tombstoneLifetime)
        return VaultContents(items: items, deleted: deleted.filter { $0.value > cutoff })
    }
}

enum VaultSealError: LocalizedError, Equatable {
    case missingKey
    case unreadable

    var errorDescription: String? {
        switch self {
        case .missingKey:
            "La clé Brocolis du coffre est introuvable sur cet iPhone : le coffre ne peut pas être déchiffré."
        case .unreadable:
            "Le coffre chiffré par Brocolis n'a pas pu être déchiffré : clé incorrecte ou données altérées."
        }
    }
}
