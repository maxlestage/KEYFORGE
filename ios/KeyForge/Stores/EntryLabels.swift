import Foundation

/// Un dossier ou une étiquette, tous coffres confondus. Ce ne sont que des noms portés par les entrées.
struct EntryLabel: Equatable, Identifiable, Sendable {
    enum Kind: Sendable { case folder, tag }

    var kind: Kind
    var summary: LabelSummary

    var id: String { "\(kind) \(name)" }
    /// L'étiquette, ou le chemin entier du dossier.
    var name: String { summary.name }
    private var path: [String] { kind == .folder ? Self.path(name) : [name] }

    /// Le dernier nom du chemin, sous ceux qui le contiennent.
    var shortName: String { path.last ?? name }
    var depth: Int { path.count - 1 }
    var total: Int { summary.active + summary.archived + summary.trashed }
    var contents: String { entryCounts(summary.active, archived: summary.archived, trashed: summary.trashed) }

    /// Les noms d'un chemin, sans vide ni espace autour, comme le cœur les lit.
    private static func path(_ text: String) -> [String] {
        text.split(separator: "/").map { String($0).trimmed }.filter { !$0.isEmpty }
    }

    /// Ce que le cœur rangera sous ce nom saisi. Vide : rien.
    func tidied(_ typed: String) -> String {
        kind == .folder ? Self.path(typed).joined(separator: "/") : typed.trimmed
    }

    /// Vrai si ce nom est celui du dossier où KeyForge garde les messages reçus, pas encore rangés.
    func isReserved(_ typed: String) -> Bool { kind == .folder && Self.isInbox(tidied(typed)) }

    /// Ce dossier, ou un nom qu'il contient.
    fileprivate static func isInbox(_ folder: String) -> Bool {
        let inbox = Inbox.folder.folded
        return folder.folded == inbox || folder.folded.hasPrefix(inbox + "/")
    }

    /// Celui qui porte déjà ce nom, et à qui le renommer le réunirait. Ni la casse ni les accents ne
    /// comptent. Son propre nom, ou un nom qu'il contient, n'en est pas un autre.
    func merging(into typed: String, among labels: [EntryLabel]) -> EntryLabel? {
        let new = tidied(typed).folded
        guard new != name.folded, kind == .tag || !new.hasPrefix(name.folded + "/") else { return nil }
        return labels.first { $0.kind == kind && $0.name.folded == new }
    }

    /// Ce que le supprimer fait, à confirmer. Le cœur n'efface aucune entrée.
    func deletionNote(among labels: [EntryLabel]) -> String {
        let scope = "Cela vaut pour tous les coffres, archives et corbeille comprises."
        if kind == .tag {
            return "Aucune entrée n'est effacée\u{A0}: l'étiquette est retirée de \(counted(total, "entrée", "entrées")). \(scope)"
        }
        let inside = labels.filter { $0.kind == .folder && $0.name.folded.hasPrefix(name.folded + "/") }
        let hasFolders = !inside.isEmpty
        let above = path.dropLast().joined(separator: "/")
        let what = hasFolders ? "ses entrées et ses sous-dossiers" : "ses entrées"
        let place = above.isEmpty ? "sortent de ce dossier" : "remontent dans «\u{A0}\(above)\u{A0}»"
        // Remontés, ceux du premier niveau peuvent en retrouver un du même nom.
        let met = inside.filter { $0.depth == depth + 1 }.compactMap { folder in
            let new = (path.dropLast() + [folder.shortName]).joined(separator: "/").folded
            return labels.first { $0.kind == .folder && $0.name.folded == new && $0.name.folded != name.folded }?.name
        }
        let merged = met.first.map { " «\u{A0}\($0)\u{A0}» existe déjà\u{A0}: les deux seront réunis, sans pouvoir être séparés ensuite." }
        return "Aucune entrée n'est effacée\u{A0}: \(what) \(place).\(merged ?? "") \(scope)"
    }
}

private extension String {
    /// Comme le cœur compare les noms : « Cœur » et « Coeur » n'en font qu'un.
    var folded: String { foldedName(text: self) }
}

extension KeyForgeSession {
    /// Les dossiers, chacun suivi de ses sous-dossiers, puis les étiquettes. Sans celui des messages reçus :
    /// renommé ou supprimé, il laisserait des messages que l'écran Recevoir ne retrouverait plus.
    func entryLabels() throws -> [EntryLabel] {
        try folderSummaries().filter { !EntryLabel.isInbox($0.name) }.map { EntryLabel(kind: .folder, summary: $0) }
            + tagSummaries().map { EntryLabel(kind: .tag, summary: $0) }
    }
}
