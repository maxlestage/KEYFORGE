import Foundation

/// Ce qu'une sauvegarde choisie peut contenir. Sans secret.
struct BackupInventory: Equatable, Sendable {
    var vaults: [VaultSummary]
    /// Archives et corbeille comprises, par titre.
    var items: [ItemSummary]
    var identities: [IdentitySummary]
    var contacts: [ContactSummary]
    var projects: [ProjectSummary]
}

/// Un fichier joint perdu ou altéré, et les entrées qui le citent.
struct DamagedEntry: Equatable, Identifiable, Sendable {
    var id: UUID
    var isMissing: Bool
    /// Les entrées, par titre. Une version passée peut le citer seule.
    var items: [ItemSummary]
}

extension KeyForgeSession {
    func backupInventory() throws -> BackupInventory {
        BackupInventory(
            vaults: try vaults(), items: try everyItem(), identities: try identities(), contacts: try contacts(),
            projects: try projects()
        )
    }

    /// Relit tous les fichiers joints : peut être long.
    func damagedEntries(tracker: OperationTracker? = nil) throws -> [DamagedEntry] {
        let damaged = try damagedDocuments(tracker: tracker)
        guard !damaged.isEmpty else { return [] }
        let items = try everyItem()
        return damaged.map { file in
            DamagedEntry(id: file.file, isMissing: file.missing, items: items.filter { file.items.contains($0.id) })
        }
    }

    private func everyItem() throws -> [ItemSummary] {
        try items(query: ItemQuery(filter: ItemFilter(state: .all), sort: .title))
    }

    /// Relit une sauvegarde sans rien restaurer. Celles de KeyForge 1 aussi, que `verifyBackup` ne lit pas :
    /// les ouvrir n'écrit rien. `isKnown` : KeyForge l'a faite ici, et la note comme vérifiée.
    func checkBackup(
        _ file: URL, phrase: SecretString, format: BackupFormat, limit: KeyCost?, tracker: OperationTracker? = nil
    ) throws -> (preview: BackupPreview, isKnown: Bool) {
        switch format {
        case .keyForge:
            let found = try verifyBackup(file: file, phrase: phrase, limit: limit, tracker: tracker)
            return (found.preview, found.known)
        case .keyForge1:
            let opened = try openBackup(file: file, phrase: phrase, limit: limit, tracker: tracker)
            defer { opened.close() }
            return (opened.preview(), false)
        }
    }
}

extension BackupInfo {
    /// Vrai si la phrase demande plus que ce que KeyForge écrit lui-même (256 Mio, 8 passes) : à accepter.
    var isCostly: Bool {
        guard let cost else { return false }
        return cost.memoryKib > 256 * 1024 || cost.passes > 8
    }
}
