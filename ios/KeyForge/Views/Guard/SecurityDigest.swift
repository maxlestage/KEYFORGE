import Foundation

// Ce que l'écran de sécurité tire de l'audit du cœur, sans rien dessiner.

/// L'audit du coffre, et le nom de ce qu'il cite.
struct SecurityDigest: Equatable, Sendable {
    /// Les constats d'un même type et d'une même gravité.
    struct Group: Equatable, Identifiable, Sendable {
        struct ID: Hashable, Sendable {
            var kind: FindingKind
            var severity: FindingSeverity
        }

        var id: ID
        var title: String
        var advice: String
        /// Ce que ces constats coûtent au score.
        var points: Int
        /// Un par constat. Plusieurs éléments vont ensemble quand ils partagent un défaut, comme des
        /// entrées au même mot de passe.
        var clusters: [[SecuritySubject]]

        var count: Int { clusters.reduce(0) { $0 + $1.count } }
        /// Vrai si chaque constat rapproche plusieurs entrées, à montrer ensemble.
        var isShared: Bool { [.reusedPassword, .similarPassword, .sharedSecret].contains(id.kind) }
    }

    var report: SecurityReport
    var names: [UUID: NamedSubject]

    /// Du plus grave au plus léger ; à gravité égale, ce qui coûte le plus d'abord.
    var groups: [Group] {
        var groups: [Group] = []
        for finding in report.findings {
            let id = Group.ID(kind: finding.kind, severity: finding.severity)
            if let index = groups.firstIndex(where: { $0.id == id }) {
                groups[index].clusters.append(finding.subjects)
            } else {
                let points = (report.score?.deductions ?? [])
                    .filter { $0.kind == finding.kind && $0.severity == finding.severity }
                    .reduce(0) { $0 + Int($1.points) }
                groups.append(Group(
                    id: id, title: finding.title, advice: finding.advice, points: points, clusters: [finding.subjects]
                ))
            }
        }
        // Le tri de Swift n'est pas garanti stable : le rang d'origine départage.
        return groups.enumerated().sorted { left, right in
            let ranks = (left.element.id.severity.rank, right.element.id.severity.rank)
            if ranks.0 != ranks.1 { return ranks.0 > ranks.1 }
            if left.element.points != right.element.points { return left.element.points > right.element.points }
            return left.offset < right.offset
        }.map(\.element)
    }

    /// La première chose à corriger.
    var firstFix: SecurityFix? {
        guard let group = groups.first else { return nil }
        // Une sauvegarde absente ne désigne rien.
        let subject = group.clusters.first?.first
        let remedy = group.id.kind.remedy
        switch remedy {
        case .backUp, .verifyBackup:
            return SecurityFix(
                kind: group.id.kind, severity: group.id.severity, title: group.title, detail: group.advice,
                action: remedy == .backUp ? "Sauvegarder maintenant" : "Vérifier la sauvegarde", route: remedy ?? .security
            )
        default:
            guard group.count == 1, let subject, let named = names[subject.id], let route = named.route else {
                return SecurityFix(
                    kind: group.id.kind, severity: group.id.severity, title: group.title,
                    detail: "\(counted(group.count, "élément concerné", "éléments concernés")). \(group.advice)",
                    action: "Voir ce qu'il faut corriger", route: .security
                )
            }
            return SecurityFix(
                kind: group.id.kind, severity: group.id.severity, title: group.title,
                detail: "«\u{A0}\(named.name)\u{A0}». \(group.advice)", action: "Ouvrir «\u{A0}\(named.name)\u{A0}»", route: route
            )
        }
    }
}

/// Une correction à proposer, et où la faire.
struct SecurityFix: Equatable, Sendable {
    var kind: FindingKind
    var severity: FindingSeverity
    var title: String
    var detail: String
    var action: String
    var route: ControlRoute
}

extension KeyForgeSession {
    /// L'audit relit chaque mot de passe : un instant de plus que l'état d'ensemble.
    func securityDigest() throws -> SecurityDigest {
        let report = try securityReport()
        return SecurityDigest(report: report, names: try names(of: Set(report.findings.flatMap(\.subjects).map(\.id))))
    }
}

extension SecurityScore {
    /// Le score en un mot.
    var verdict: String {
        switch value {
        case 95...: "Excellent"
        case 80..<95: "Solide"
        case 50..<80: "À renforcer"
        default: "Fragile"
        }
    }
}

extension FindingSeverity {
    var rank: Int {
        switch self {
        case .advice: 0
        case .low: 1
        case .medium: 2
        case .high: 3
        case .critical: 4
        }
    }

    var label: String {
        switch self {
        case .critical: "À corriger maintenant"
        case .high: "À corriger vite"
        case .medium: "À corriger"
        case .low: "À l'occasion"
        case .advice: "Conseils"
        }
    }
}

extension ScoreCategory {
    var label: String {
        switch self {
        case .strength: "Robustesse"
        case .reuse: "Réutilisation"
        case .backup: "Sauvegarde"
        case .expiry: "Échéances"
        case .age: "Ancienneté"
        case .sites: "Sites"
        case .contacts: "Contacts"
        }
    }
}

extension FindingKind {
    /// Où se corrige ce constat, quand ce n'est pas dans l'élément lui-même.
    var remedy: ControlRoute? {
        switch self {
        case .backupMissing, .backupStale, .backupOutdated: .backUp
        case .backupUnverified: .verifyBackup
        default: nil
        }
    }

    var symbol: String {
        switch self {
        case .weakPassword: "lock.open.fill"
        case .reusedPassword: "doc.on.doc.fill"
        case .similarPassword: "equal.circle.fill"
        case .oldPassword: "hourglass"
        case .expired, .certificateExpired, .identityExpired: "calendar.badge.exclamationmark"
        case .expiringSoon: "calendar"
        case .rotationDue: "arrow.triangle.2.circlepath"
        case .missingSecondFactor: "clock.badge.checkmark.fill"
        case .insecureSite: "globe"
        case .unverifiedContact: "person.crop.circle.badge.questionmark"
        case .backupMissing, .backupStale, .backupUnverified, .backupOutdated: "externaldrive.fill"
        case .weakSecret: "lock.open.fill"
        case .sharedSecret: "doc.on.doc.fill"
        case .weakKey: "exclamationmark.shield.fill"
        case .notYetValid: "calendar"
        case .recoveryCodesLow: "lifepreserver.fill"
        }
    }
}
