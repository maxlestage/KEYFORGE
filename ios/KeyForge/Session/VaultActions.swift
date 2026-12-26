import Foundation

// Les gestes des écrans du coffre, au-dessus de ceux de `VaultStore`.

/// Pourquoi un geste n'a pas eu lieu. L'entrée n'a pas été touchée.
enum ItemEditError: LocalizedError, Equatable {
    /// Un autre appareil en a fait une entrée d'un autre type pendant la saisie.
    case kindChanged
    /// La liste des codes de secours n'est plus celle qui était à l'écran.
    case codesChanged

    var errorDescription: String? {
        switch self {
        case .kindChanged: "Cette entrée a changé de type entre-temps. Rien n'a été modifié."
        case .codesChanged: "Ces codes ont changé entre-temps. Relisez la liste, puis recommencez."
        }
    }
}

/// Dit à un travail qui s'achève si l'écran qui l'attend est encore là. Un `@State` ne le dirait pas :
/// SwiftUI l'oublie avec la vue. À relier par `.tracksPresence(_:)`.
@MainActor
final class ScreenPresence {
    private(set) var isGone = false

    func came() { isGone = false }
    func left() { isGone = true }
}

extension VaultStore {
    // MARK: Lister

    func facets(_ state: ItemState, vault: UUID? = nil) async throws -> ItemFacets {
        try await read { try $0.facets(state, vault: vault) }
    }

    // MARK: Saisir

    /// Enregistre une saisie neuve, coffre ouvert ou fermé ; rend les entrées créées. Un export de
    /// Google Authenticator en donne plusieurs.
    @discardableResult
    func create(_ draft: ItemDraft, in vault: UUID? = nil) async throws -> [UUID] {
        try await add(to: vault) { try draft.items(in: $0) }
    }

    /// Reporte une saisie sur l'entrée, relue à l'instant.
    func update(_ id: UUID, with draft: ItemDraft, since original: ItemDraft) async throws {
        try await change { session in
            var item = try session.item(id: id)
            guard try draft.apply(to: &item, since: original) else { throw ItemEditError.kindChanged }
            _ = try session.saveItem(item: item)
        }
    }

    // MARK: Ranger

    @discardableResult
    func duplicate(_ id: UUID) async throws -> UUID {
        try await change { try $0.duplicate(id: id) }
    }

    func addTag(_ tag: String, to ids: [UUID]) async throws {
        try await change { _ = try $0.addTag(ids: ids, tag: tag) }
    }

    func removeTag(_ tag: String, from ids: [UUID]) async throws {
        try await change { _ = try $0.removeTag(ids: ids, tag: tag) }
    }

    /// Vide : sans dossier.
    func setFolder(_ folder: String, of ids: [UUID]) async throws {
        try await change { _ = try $0.setFolder(ids: ids, folder: folder) }
    }

    /// Renomme un dossier ou une étiquette partout ; un nom déjà pris réunit les deux.
    func rename(_ label: EntryLabel, to name: String) async throws {
        guard !label.isReserved(name) else {
            throw KeyForgeError.Core(code: .refused, message: "KeyForge réserve ce nom aux messages reçus.")
        }
        try await relabel {
            switch label.kind {
            case .folder: try $0.renameFolder(folder: label.name, newName: name)
            case .tag: try $0.renameTag(tag: label.name, newName: name)
            }
        }
    }

    /// Supprime un dossier ou une étiquette, jamais les entrées qui le portent.
    func delete(_ label: EntryLabel) async throws {
        try await relabel {
            switch label.kind {
            case .folder: try $0.deleteFolder(folder: label.name)
            case .tag: try $0.deleteTag(tag: label.name)
            }
        }
    }

    private func relabel(_ body: @escaping @Sendable (KeyForgeSession) throws -> Int) async throws {
        try await change {
            guard try body($0) > 0 else {
                throw KeyForgeError.Core(code: .notFound, message: "Aucune entrée ne porte plus ce nom.")
            }
        }
    }

    // MARK: Codes de secours

    /// Coche ou décoche le code de rang `index`. `code` : celui qui est à l'écran à ce rang.
    func setRecoveryCode(_ index: Int, _ code: SecretString, of id: UUID, isUsed: Bool) async throws {
        try await change { session in
            let item = try session.item(id: id)
            guard case .recovery(let codes) = item.payload, codes.codes.indices.contains(index),
                  codes.codes[index].code == code
            else { throw ItemEditError.codesChanged }
            guard (codes.codes[index].usedAt != nil) != isUsed else { return }
            if isUsed {
                _ = try session.useRecoveryCode(id: id, index: index)
            } else {
                try session.releaseRecoveryCode(id: id, index: index)
            }
        }
    }

    /// Coche le premier code encore valable, et le rend.
    func takeRecoveryCode(of id: UUID) async throws -> SecretString {
        try await change { try $0.useRecoveryCode(id: id, index: nil) }
    }
}
