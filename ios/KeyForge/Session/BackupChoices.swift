import Foundation

/// Ce qu'une sauvegarde choisie peut contenir. Sans secret.
struct BackupInventory: Equatable, Sendable {
    var vaults: [VaultSummary]
    /// Archives et corbeille comprises, par titre.
    var items: [ItemSummary]
    var identities: [IdentitySummary]
    var contacts: [ContactSummary]
    var projects: [ProjectSummary]
    /// Le projet de chaque secret de développement, archives et corbeille comprises.
    var projectOf: [UUID: UUID] = [:]

    /// Pourquoi cette entrée est déjà dans ce choix. `nil` : elle se choisit, ou non.
    func reason(for item: ItemSummary, in selection: BackupSelection) -> String? {
        if selection.vaults.contains(item.vault) { return "Déjà avec son coffre" }
        return projectOf[item.id].map(selection.projects.contains) == true ? "Déjà avec son projet" : nil
    }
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
        let items = try everyItem()
        var inventory = BackupInventory(
            vaults: try vaults(), items: items, identities: try identities(), contacts: try contacts(), projects: try projects()
        )
        // Un résumé ne nomme pas le projet, et celui-ci ne donne que ses secrets en usage : chaque clé est
        // relue, sans garder sa valeur.
        for item in items where item.kind == .apiSecret && !inventory.projects.isEmpty {
            if case .apiSecret(let secret) = try self.item(id: item.id).payload { inventory.projectOf[item.id] = secret.project }
        }
        return inventory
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
}

extension BackupInfo {
    /// Vrai si la phrase demande plus que ce que KeyForge écrit lui-même (256 Mio, 8 passes) : à accepter.
    var isCostly: Bool {
        guard let cost else { return false }
        return cost.memoryKib > 256 * 1024 || cost.passes > 8
    }
}
