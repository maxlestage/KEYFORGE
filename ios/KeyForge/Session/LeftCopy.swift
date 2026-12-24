import Foundation

// Les identifiants que le remplissage automatique gardait, retrouvés sans leur coffre : l'app a été
// réinstallée, ou le coffre s'est abîmé et a été remplacé. `AsideShelf` les met à l'abri, `VaultKeeper` les
// reprend, et l'utilisateur décide : reprendre, plus tard, ou effacer.

/// Ce que l'app propose de reprendre. Ni titre, ni site.
struct LeftCopy: Identifiable, Equatable, Sendable {
    var id: UUID
    /// `nil` : il faut s'authentifier pour le savoir, ou la copie ne s'ouvre pas.
    var count: Int?
    var isReinstall = false
    /// La base du coffre est là aussi, en panne : effacer se fait dans « Coffres mis de côté ».
    var hasDatabase = false

    /// « KeyForge a retrouvé 12 identifiants de l'installation précédente. »
    var headline: String {
        let found = count.map { counted($0, "identifiant", "identifiants") } ?? "des identifiants"
        return "KeyForge a retrouvé \(found) \(isReinstall ? "de l'installation précédente" : "de l'ancien coffre")"
    }
}

extension AsideVault {
    var leftCopy: LeftCopy { LeftCopy(id: id, isReinstall: isReinstall, hasDatabase: hasDatabase) }
}

/// Ce que la reprise a donné : des nombres, et les entrées à nommer coffre ouvert.
struct CopyReport: Equatable, Sendable {
    /// Le nom de la copie reprise.
    var id: UUID
    var created: [UUID]
    var updated: [UUID]
    /// Les entrées dont la copie avait une autre version : dans leur historique, ou à côté pour une passkey.
    var conflicts: [UUID]
    var unchanged: Int
    /// Ce qui n'est pas repris.
    var refused: Int
    /// Des enregistrements de l'extension, gardés avec la copie, que rien n'a su lire.
    var unreadableDeposits: Int
    /// Ceux que l'extension avait faits et que l'ancien coffre n'avait pas reçus.
    var deposits: Int
    /// Tout a été relu sur le disque.
    var verified: Bool
    /// Il n'y a rien d'autre sous ce nom : pas de base en panne.
    var isLast: Bool

    init(id: UUID, found: AutofillImport, unreadableDeposits: Int, isLast: Bool) {
        (self.id, created, updated, conflicts) = (id, found.created, found.updated, found.conflicts)
        (unchanged, refused, verified) = (found.unchanged, found.refused, found.verified)
        (deposits, self.unreadableDeposits, self.isLast) = (found.deposits.done.count, unreadableDeposits, isLast)
    }

    /// Tout ce que la copie avait est dans le coffre, relu : elle ne sert plus.
    var isComplete: Bool { verified && refused == 0 && unreadableDeposits == 0 }

    /// Vrai si l'app peut proposer d'effacer l'ancienne copie.
    var canErase: Bool { isComplete && isLast }

    var taken: Int { created.count + updated.count }

    var headline: String {
        if taken > 0 {
            return counted(taken, "identifiant repris", "identifiants repris") + (verified ? (taken > 1 ? " et vérifiés" : " et vérifié") : "")
        }
        if refused > 0 || unreadableDeposits > 0 { return "Tout n'a pas été repris" }
        return conflicts.isEmpty ? "Tout était déjà dans votre coffre" : "Rien de neuf à reprendre"
    }

    struct Line: Equatable, Sendable {
        enum Tone: Equatable, Sendable { case good, plain, bad }
        var text: String
        var symbol: String
        var tone = Tone.plain
    }

    /// Une ligne par sort, dans l'ordre : repris, déjà là, différents, non repris.
    var lines: [Line] {
        var lines: [Line] = []
        if !created.isEmpty {
            lines.append(Line(text: counted(created.count, "identifiant ajouté", "identifiants ajoutés"), symbol: "plus.circle.fill", tone: .good))
        }
        if !updated.isEmpty {
            lines.append(Line(
                text: counted(updated.count, "complété ou mis à jour", "complétés ou mis à jour") + ". Leur ancien contenu est dans l'historique.",
                symbol: "arrow.triangle.2.circlepath", tone: .good
            ))
        }
        if deposits > 0 {
            lines.append(Line(
                text: counted(deposits, "enregistrement du remplissage automatique versé.", "enregistrements du remplissage automatique versés."),
                symbol: "tray.and.arrow.down.fill", tone: .good
            ))
        }
        if unchanged > 0 { lines.append(Line(text: counted(unchanged, "déjà là", "déjà là"), symbol: "equal.circle.fill")) }
        if !conflicts.isEmpty {
            lines.append(Line(
                text: counted(conflicts.count, "différent", "différents") + "\u{A0}: votre coffre garde sa version, et l'autre est rangée dans l'historique de l'entrée. Une autre passkey, elle, est rangée à côté.",
                symbol: "clock.arrow.circlepath"
            ))
        }
        if refused > 0 {
            lines.append(Line(
                text: counted(refused, "non repris", "non repris") + "\u{A0}: contraire aux règles du coffre. L'ancienne copie est gardée.",
                symbol: "exclamationmark.triangle.fill", tone: .bad
            ))
        }
        if unreadableDeposits > 0 {
            lines.append(Line(
                text: counted(unreadableDeposits, "enregistrement illisible, gardé", "enregistrements illisibles, gardés") + " avec l'ancienne copie.",
                symbol: "exclamationmark.triangle.fill", tone: .bad
            ))
        }
        return lines
    }

    /// Ce que l'instantané ne contenait pas.
    static let missing = "Le remplissage automatique ne gardait que les identifiants, les codes de validation et les passkeys. Notes, dossiers, étiquettes, champs ajoutés, cartes, documents, identités et entrées archivées n'y étaient pas\u{A0}: seule une sauvegarde, ou iCloud, peut les ramener."
}

/// Pourquoi une copie ne se reprend pas. Rien n'a changé, et elle est toujours là.
enum CopyTrouble: LocalizedError, Equatable {
    case gone
    case keyMissing
    /// La Secure Enclave ne rend pas la clé.
    case otherDevice
    case unreadable
    case newerVersion

    /// L'échec d'une clé.
    init(_ error: any Error) {
        switch error {
        case VaultEnclaveError.refused, VaultEnclaveError.unavailable: self = .otherDevice
        case let error as KeyRingError where error == .authenticationRequired: self = .otherDevice
        default: self = .unreadable
        }
    }

    /// Un refus du cœur qui tient à la copie. `nil` : il tient à autre chose, et son message le dit.
    init?(_ error: KeyForgeError) {
        switch error.code {
        case .damaged, .corrupted, .unsupported, .tooLarge: self = .unreadable
        case .newerVersion: self = .newerVersion
        default: return nil
        }
    }

    var errorDescription: String? {
        switch self {
        case .gone:
            "Cette copie n'est plus sur cet appareil."
        case .keyMissing:
            "Le trousseau de cet appareil n'a plus la clé de ces identifiants. Rien n'a changé, et la copie est gardée."
        case .otherDevice:
            "La clé de ces identifiants est gardée par une Secure Enclave qui ne la rend pas\u{A0}: celle d'un autre appareil, ou celle-ci avant que l'appareil n'ait été effacé ou son code retiré. Elle ne s'ouvre que là où elle est née. Rien n'a changé, et la copie est gardée\u{A0}: passez par une sauvegarde, ou par iCloud."
        case .unreadable:
            "Cette copie est abîmée, ou sa clé n'est pas la bonne\u{A0}: rien n'en a été repris, et votre coffre n'a pas changé. Elle est gardée."
        case .newerVersion:
            "Cette copie semble venir d'une version plus récente de KeyForge. Mettez l'app à jour, puis recommencez\u{A0}: rien n'a changé, et la copie est gardée."
        }
    }
}
