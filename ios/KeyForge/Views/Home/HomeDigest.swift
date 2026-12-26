import Foundation

// Ce que l'accueil décide de montrer, sans rien dessiner.

/// Où en est Brocolis : son identité, ce qui attend d'être rangé, qui reste à vérifier.
struct BrocolisStanding: Equatable, Sendable {
    /// `nil` : aucune identité encore.
    var identity: IdentityState?
    var toFile: Int
    var toVerify: Int

    /// Ce que l'accueil en dit, une ligne par sujet ; l'identité d'abord. `needsCare` : quelque chose est à faire.
    var lines: [(title: String, detail: String, symbol: String, needsCare: Bool)] {
        var lines: [(String, String, String, Bool)] = []
        switch identity {
        case .inService?:
            lines.append(("Identité prête", "Donnez votre paquet de clés à qui veut vous écrire.", "checkmark.seal.fill", false))
        case nil:
            lines.append(("Identité à créer", "Pour envoyer et recevoir des secrets chiffrés.", "person.badge.plus", false))
        case .expired(let date)?:
            lines.append((
                "Identité expirée", "Elle a expiré \(date.relativeDay())\u{A0}: elle lit encore, mais n'envoie plus.",
                "calendar.badge.exclamationmark", true
            ))
        case .replaced?, .revoked?: break
        }
        if toFile > 0 {
            lines.append((counted(toFile, "message à ranger", "messages à ranger"), "Dans Partage, Recevoir.", "tray.full.fill", true))
        }
        if toVerify > 0 {
            lines.append((
                counted(toVerify, "contact à vérifier", "contacts à vérifier"), "Comparez l'empreinte de vive voix, une fois.",
                "person.crop.circle.badge.questionmark", true
            ))
        }
        return lines
    }
}

/// L'état d'ensemble, et le nom de ce que le journal cite. Aucun secret.
struct HomeDigest: Equatable, Sendable {
    var overview: Overview
    var brocolis: BrocolisStanding
    var names: [UUID: NamedSubject]

    /// Rien n'a encore été rangé : ni score, ni sauvegarde à réclamer.
    var isEmpty: Bool {
        overview.items.isEmpty && overview.archived == 0 && overview.trashed == 0
            && overview.identities == 0 && overview.contacts == 0
    }

    var active: Int { overview.items.reduce(0) { $0 + $1.count } }
}

extension KeyForgeSession {
    func homeDigest() throws -> HomeDigest {
        let overview = try overview()
        let brocolis = BrocolisStanding(
            identity: try currentIdentity()?.state(), toFile: try messagesToFile(), toVerify: Int(overview.unverifiedContacts)
        )
        return HomeDigest(
            overview: overview, brocolis: brocolis, names: try names(of: Set(overview.recent.compactMap(\.subject)))
        )
    }
}

/// Où en est la sauvegarde.
struct BackupStanding: Equatable, Sendable {
    enum Need: Equatable, Sendable {
        /// Jamais faite.
        case missing
        /// Plus de trente jours.
        case stale
        /// Des éléments ont changé depuis.
        case outdated(Int)
        /// Pas relue depuis qu'elle a été écrite.
        case unverified
        case none
    }

    var last: BackupRecord?
    var need: Need
    /// iCloud garde aussi le coffre, mais pas tout.
    var isSynced: Bool

    /// Les constats viennent du cœur : l'accueil et l'audit disent la même chose.
    init(last: BackupRecord?, findings: [SecurityFinding], isSynced: Bool = false) {
        (self.last, self.isSynced) = (last, isSynced)
        func finding(_ kind: FindingKind) -> SecurityFinding? { findings.first { $0.kind == kind } }
        if last == nil {
            need = .missing
        } else if finding(.backupStale) != nil {
            need = .stale
        } else if let changes = finding(.backupOutdated) {
            need = .outdated(changes.subjects.count)
        } else if last?.verifiedAt == nil {
            need = .unverified
        } else {
            need = .none
        }
    }

    /// Ce que contient la dernière, et ce qu'il faut en faire.
    var detail: String { last.map { "\($0.contents). \(explanation)" } ?? explanation }

    /// `now` : pour les tests.
    func title(now: Date = Date()) -> String {
        guard let last else { return "Jamais sauvegardé" }
        return "Dernière sauvegarde \(last.createdAt.relativeDay(to: now))"
    }

    var explanation: String {
        switch need {
        case .missing where isSynced:
            "iCloud ne garde ni les fichiers joints, ni les identités, ni les contacts\u{A0}: seule une sauvegarde chiffrée les garde, où vous voulez."
        case .missing:
            "Ce coffre n'est que sur cet appareil. Perdu ou cassé, il emporterait tout\u{A0}: une sauvegarde chiffrée se garde où vous voulez."
        case .stale:
            "Elle a plus de trente jours. Refaites-en une pour garder ce qui a changé."
        case .outdated(let count):
            "\(counted(count, "élément a changé", "éléments ont changé")) depuis\u{A0}: cette sauvegarde ne les contient pas."
        case .unverified:
            "Elle était bonne à l'écriture. Vérifiez le fichier que vous avez gardé\u{A0}: cela prouve que lui et votre phrase rendraient bien le coffre."
        case .none:
            "Elle contient tout, et a été relue en entier."
        }
    }
}

extension KeyForgeSession {
    /// Demande un audit entier : le reste de l'écran ne l'attend pas.
    func backupStanding(isSynced: Bool = false) throws -> BackupStanding {
        BackupStanding(last: try overview().lastBackup, findings: try securityReport().findings, isSynced: isSynced)
    }
}

extension Date {
    /// « aujourd'hui », « hier », « il y a 12 jours », « le 3 mars 2026 ».
    func relativeDay(to now: Date = Date(), calendar: Calendar = .current) -> String {
        let days = calendar.dateComponents(
            [.day], from: calendar.startOfDay(for: self), to: calendar.startOfDay(for: now)
        ).day ?? 0
        switch days {
        case 0: return "aujourd'hui"
        case 1: return "hier"
        case 2...30: return "il y a \(days) jours"
        case -1: return "demain"
        case -30 ... -2: return "dans \(-days) jours"
        default: return "le \(formatted(.dateTime.day().month(.wide).year().locale(Locale(identifier: "fr_FR"))))"
        }
    }
}

extension StartupState {
    /// Un coffre simplement fermé : l'accueil garde sa forme. Les autres états ont leur écran.
    var isPlainlyClosed: Bool {
        switch self {
        case .closed(nil), .closed(.renewal), .closed(.autofillKey): true
        default: false
        }
    }

    /// Ce que l'ouverture terminera.
    var interruptionNote: String? {
        switch self {
        case .closed(.renewal): "Le renouvellement des clés a été interrompu. L'ouverture le terminera."
        case .closed(.autofillKey): "La clé du remplissage automatique manque. L'ouverture en créera une autre."
        default: nil
        }
    }
}
