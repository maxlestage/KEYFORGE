import Foundation

/// « 1 entrée », « 3 entrées ».
func counted(_ count: Int, _ one: String, _ many: String) -> String {
    "\(count.formatted()) \(count > 1 ? many : one)"
}

/// « 12 entrées, 2 archivées, 1 à la corbeille ».
func entryCounts(_ active: Int, archived: Int, trashed: Int) -> String {
    [
        counted(active, "entrée", "entrées"),
        archived > 0 ? counted(archived, "archivée", "archivées") : nil,
        trashed > 0 ? "\(trashed)\u{A0}à\u{A0}la\u{A0}corbeille" : nil,
    ].compactMap { $0 }.joined(separator: ", ")
}

/// « 30 s », « 2 min », « 4 h ».
func durationLabel(_ seconds: UInt32) -> String {
    switch seconds {
    case 0: "Aussitôt"
    case let value where value % 3600 == 0: "\(value / 3600) h"
    case let value where value % 60 == 0: "\(value / 60) min"
    default: "\(seconds) s"
    }
}

extension SyncReason {
    /// Pourquoi un élément d'iCloud a été laissé de côté.
    var label: String {
        switch self {
        case .altered: "abîmé dans iCloud"
        case .otherKey: "scellé par une autre clé"
        case .newer: "écrit par une version plus récente de KeyForge"
        case .invalid: "contraire aux règles de KeyForge"
        case .tooLarge: "trop grand pour iCloud, gardé sur cet appareil"
        case .vaultMissing: "arrivé avant son coffre, repris plus tard"
        case .conflict: "en conflit avec un élément de cet appareil"
        case .unfaithful: "pas relu à l'identique, gardé sur cet appareil"
        }
    }
}

extension SyncStatus {
    /// Synchronisé, mais pas tout.
    var isIncomplete: Bool { mode == .on && (problem != nil || !ignored.isEmpty) }

    var title: String {
        switch mode {
        case .off: "Synchronisation coupée"
        case .waiting: "En attente de la clé d'iCloud"
        case .on: isIncomplete ? "Synchronisation incomplète" : "Coffre synchronisé"
        }
    }

    var detail: String {
        switch mode {
        case .off:
            return "Ce coffre n'est que sur cet appareil."
        case .waiting:
            return "Votre compte a un coffre, dont la clé n'est pas encore arrivée ici. KeyForge réessaie à chaque ouverture."
        case .on:
            if let problem { return problem }
            if !ignored.isEmpty {
                return "\(counted(ignored.count, "élément laissé", "éléments laissés")) de côté, sans être effacés."
            }
            return mergedAt.map { "À jour \($0.formatted(.relative(presentation: .named)))" } ?? "Il se met à jour à l'ouverture."
        }
    }

    var symbol: String {
        switch mode {
        case .off: "icloud.slash"
        case .waiting: "icloud"
        case .on: isIncomplete ? "exclamationmark.icloud.fill" : "checkmark.icloud.fill"
        }
    }
}
