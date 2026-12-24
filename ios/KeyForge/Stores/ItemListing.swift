import Foundation

/// Ce qu'une liste d'entrées montre, et dans quel ordre.
struct ItemListing: Equatable, Hashable, Sendable {
    var state = ItemState.active
    /// `nil` : tous les coffres.
    var vault: UUID?
    var kind: ItemKind?
    var tag: String?
    /// Un dossier et ses sous-dossiers ; vide : les entrées sans dossier.
    var folder: String?
    var favorites = false
    /// Celles qui portent un code de validation, quel que soit leur type.
    var codes = false
    var sort = ItemSort.title

    /// Une recherche classe par pertinence, sauf si un autre ordre que celui par défaut a été choisi.
    func query(_ text: String = "") -> ItemQuery {
        let text = text.trimmed
        return ItemQuery(
            filter: ItemFilter(
                state: state, vault: vault, kinds: kind.map { [$0] } ?? [], tag: tag, folder: folder, favorites: favorites
            ),
            sort: !text.isEmpty && sort == .title ? .relevance : sort, text: text, withOtp: codes
        )
    }

    /// Vrai si une partie des entrées de cet état est laissée de côté.
    var isFiltered: Bool { self != ItemListing(state: state, sort: sort) }

    /// Tout remontrer, dans le même ordre.
    mutating func showAll() { self = ItemListing(state: state, sort: sort) }

    /// Tout ce que compte `ItemFacets` : le même coffre, sans autre filtre.
    var everything: ItemListing { ItemListing(state: state, vault: vault, sort: sort) }

    /// Oublie ce qui n'existe plus : un coffre supprimé, la dernière entrée d'une étiquette…
    mutating func forgetMissing(in facets: ItemFacets, vaults: [UUID]) {
        if let vault, !vaults.contains(vault) { self.vault = nil }
        if let tag, !facets.tags.contains(tag) { self.tag = nil }
        if let folder, !folder.isEmpty, !facets.folders.contains(folder) { self.folder = nil }
        if let kind, facets.kinds[kind] == nil { self.kind = nil }
        if favorites, facets.favorites == 0 { favorites = false }
        if codes, facets.codes == 0 { codes = false }
    }

    /// Les filtres en vigueur, en clair.
    func summary(vaults: [VaultSummary]) -> String {
        var parts: [String] = []
        if let vault, let details = vaults.first(where: { $0.id == vault })?.details { parts.append(details.name) }
        if let kind { parts.append(kind.plural) }
        if favorites { parts.append("Favoris") }
        if codes { parts.append("Avec un code") }
        if let folder { parts.append(folder.isEmpty ? "Sans dossier" : folder) }
        if let tag { parts.append(tag) }
        return parts.joined(separator: " · ")
    }
}

/// Ce par quoi une liste peut se filtrer.
struct ItemFacets: Equatable, Sendable {
    var count = 0
    var kinds: [ItemKind: Int] = [:]
    var favorites = 0
    var codes = 0
    var tags: [String] = []
    /// Les dossiers et leurs dossiers parents.
    var folders: [String] = []

    /// Les types présents, dans l'ordre où ils se proposent.
    var orderedKinds: [ItemKind] {
        (ContentDraft.kinds + [.document, .passkey, .identity]).filter { kinds[$0] != nil }
    }

    /// « A/B » se range sous « A », même si « A » ne contient rien d'autre.
    static func tree(_ folders: [String]) -> [String] {
        let all = folders.flatMap { folder in
            let parts = folder.split(separator: "/")
            return parts.indices.map { parts[...$0].joined(separator: "/") }
        }
        return Set(all).sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }
}

extension KeyForgeSession {
    /// De quoi filtrer les entrées d'un état, dans un coffre ou dans tous.
    func facets(_ state: ItemState, vault: UUID?) throws -> ItemFacets {
        let filter = ItemFilter(state: state, vault: vault)
        var facets = ItemFacets(tags: try tags(filter: filter), folders: ItemFacets.tree(try folders(filter: filter)))
        for item in try items(query: ItemQuery(filter: filter, sort: .title)) {
            facets.count += 1
            facets.kinds[item.kind, default: 0] += 1
            if item.favorite { facets.favorites += 1 }
            if item.hasOtp { facets.codes += 1 }
        }
        return facets
    }
}

extension ItemSort {
    /// Les ordres à proposer.
    static let choices: [ItemSort] = [.title, .updated, .created, .expiry]

    var label: String {
        switch self {
        case .relevance: "Pertinence"
        case .title: "Titre"
        case .updated: "Dernières modifiées"
        case .created: "Dernières ajoutées"
        case .expiry: "Échéance"
        }
    }
}

extension ItemKind {
    var plural: String {
        switch self {
        case .login: "Identifiants"
        case .secureNote: "Notes"
        case .apiSecret: "Clés d'API"
        case .sshKey: "Clés SSH"
        case .certificate: "Certificats"
        case .otp: "Codes de validation"
        case .recovery: "Codes de secours"
        case .identity: "Identités"
        case .document: "Documents"
        case .payment: "Cartes"
        case .passkey: "Passkeys"
        }
    }
}

// MARK: - Copier depuis la liste

extension ItemKind {
    /// Le secret qui se copie sans ouvrir la fiche, et ce qu'en dire s'il manque. `nil` : la fiche seule en
    /// décide. Un code de secours se copie là-bas, où il se coche.
    var copying: (label: String, missing: String)? {
        switch self {
        case .login: ("Copier le mot de passe", "Cette entrée n'a pas de mot de passe")
        case .payment: ("Copier le numéro", "Cette carte n'a pas de numéro")
        case .apiSecret: ("Copier la valeur", "Cette clé n'a pas de valeur")
        case .secureNote: ("Copier la note", "Cette note est vide")
        case .sshKey, .certificate, .otp, .recovery, .identity, .document, .passkey: nil
        }
    }
}

extension Payload {
    /// Le secret que `ItemKind.copying` annonce. `nil` : aucun, ou vide.
    var copied: SecretString? {
        let found: SecretString? = switch self {
        case .login(let login): login.password
        case .payment(let card): card.number
        case .apiSecret(let secret): secret.value
        case .secureNote(let note): note.content
        default: nil
        }
        return found?.isEmpty == false ? found : nil
    }
}
