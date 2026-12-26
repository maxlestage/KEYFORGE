import Foundation

// Ce que les écrans disent d'une identité, d'un contact ou d'un certificat.

extension IdentityType {
    var label: String {
        switch self {
        case .brocolis: "Identité Brocolis"
        case .ssh: "Clé SSH"
        case .signing: "Clé de signature"
        case .certificate: "Certificat"
        }
    }

    var symbol: String {
        switch self {
        case .brocolis: "atom"
        case .ssh: "terminal.fill"
        case .signing: "signature"
        case .certificate: "checkmark.seal.fill"
        }
    }

    /// Ce que change une échéance choisie, une fois passée. Un certificat a la sienne.
    var expiryConsequence: String {
        switch self {
        case .brocolis: "Passé cette date, elle n'envoie plus rien, mais lit encore ce qu'on lui envoie. Une autre échéance, ou aucune, la remet en service."
        case .signing: "Passé cette date, elle ne signe plus. Les signatures déjà faites se vérifient encore. Une autre échéance, ou aucune, la remet en service."
        case .ssh: "KeyForge la signale trente jours avant. Vos serveurs, eux, l'acceptent tant que vous n'y retirez pas sa clé publique."
        case .certificate: "Elle vient du certificat."
        }
    }

    /// À quoi sert encore la partie publique d'une identité hors service. `nil` : à rien, elle ne se donne plus.
    var formerKeyUse: String? {
        switch self {
        case .brocolis: nil
        case .ssh: "Sa clé publique sert encore à la retrouver sur vos serveurs, pour l'en retirer."
        case .signing: "Sa clé publique sert encore à vérifier vos anciennes signatures."
        case .certificate: "Sa partie publique sert encore à le désigner auprès de l'autorité qui l'a émis."
        }
    }
}

extension SyncStatus {
    /// Où vont les passkeys du coffre. Celles d'Apple sont ailleurs, et c'est dit aussi.
    var passkeyNotes: [String] {
        let own = switch mode {
        case .off: "Ces passkeys sont dans votre coffre KeyForge et restent sur cet appareil."
        case .waiting: "Ces passkeys sont dans votre coffre KeyForge. Elles suivront sa synchronisation iCloud, qui attend encore la clé du compte."
        case .on: "Ces passkeys sont dans votre coffre KeyForge et suivent sa synchronisation iCloud."
        }
        return [
            own,
            "Celles de l'app Mots de passe d'Apple sont gérées et synchronisées par Apple\u{A0}: elles n'apparaissent pas ici.",
        ]
    }
}

extension ItemQuery {
    /// Les clés SSH et les certificats rangés comme entrées, à côté des identités.
    static let vaultKeys = ItemQuery(filter: ItemFilter(state: .active, kinds: [.sshKey, .certificate]), sort: .title)
}

extension NewIdentityKind {
    static let all: [NewIdentityKind] = [.ssh(.ed25519), .ssh(.p256), .signing, .brocolis]

    var label: String {
        switch self {
        case .ssh(.ed25519): "Clé SSH Ed25519"
        case .ssh(.p256): "Clé SSH P-256"
        case .signing: "Clé de signature"
        case .brocolis: "Identité Brocolis"
        }
    }

    var use: String {
        switch self {
        case .ssh(.ed25519): "Se connecter à un serveur, à GitHub ou GitLab. Le bon choix dans la plupart des cas."
        case .ssh(.p256): "Pour un serveur qui refuse Ed25519 (ecdsa-sha2-nistp256)."
        case .signing: "Prouver qu'un texte ou un fichier vient de vous, sans le chiffrer (Ed25519)."
        case .brocolis: "Recevoir et envoyer des secrets chiffrés, même face à un ordinateur quantique."
        }
    }

    var type: IdentityType {
        switch self {
        case .ssh: .ssh
        case .signing: .signing
        case .brocolis: .brocolis
        }
    }

    var suggestedName: String {
        switch self {
        case .ssh: "Ma clé SSH"
        case .signing: "Ma signature"
        case .brocolis: "Mon identité"
        }
    }
}

extension PublicKeyAlgorithm {
    var label: String {
        switch self {
        case .ed25519: "Ed25519"
        case .x25519: "X25519"
        case .mlKem768: "ML-KEM-768"
        case .p256: "ECDSA P-256"
        case .brocolisBundle: "X25519 + ML-KEM-768"
        case .x509: "X.509"
        }
    }
}

extension SelfSigned {
    var label: String {
        switch self {
        case .no: "Non"
        case .yes: "Oui, signature vérifiée"
        case .unverified: "Oui, d'après lui\u{A0}: signature non vérifiable ici"
        case .invalid: "Il le prétend, mais sa signature est fausse"
        }
    }
}

extension ContactStatus {
    var label: String {
        switch self {
        case .unverified: "Empreinte jamais comparée"
        case .verified: "Empreinte vérifiée"
        case .revoked: "Révoqué"
        }
    }

    var symbol: String {
        switch self {
        case .unverified: "exclamationmark.shield.fill"
        case .verified: "checkmark.seal.fill"
        case .revoked: "nosign"
        }
    }
}

/// Où en est une identité.
enum IdentityState: Equatable {
    case inService
    case expired(Date)
    case replaced(Date, by: UUID)
    case revoked(Date, reason: String)

    var label: String {
        switch self {
        case .inService: "En service"
        case .expired: "Expirée"
        case .replaced: "Remplacée"
        case .revoked: "Révoquée"
        }
    }

    var symbol: String {
        switch self {
        case .inService: "checkmark.circle.fill"
        case .expired: "calendar.badge.exclamationmark"
        case .replaced: "arrow.triangle.2.circlepath"
        case .revoked: "nosign"
        }
    }
}

extension IdentitySummary {
    /// « Clé SSH · Ed25519 ».
    var kindLabel: String {
        guard let algorithm, identityType != .certificate else { return identityType.label }
        return "\(identityType.label) · \(algorithm.label)"
    }

    func state(at date: Date = Date()) -> IdentityState {
        switch status {
        case .rotated(let at, let by): .replaced(at, by: by)
        case .revoked(let at, let reason): .revoked(at, reason: reason)
        case .active: if let expiresAt, expiresAt <= date { .expired(expiresAt) } else { .inService }
        }
    }

    var isActive: Bool { status == .active }

    /// Pourquoi sa partie publique ne se donne plus.
    var outOfServiceNote: String {
        switch status {
        case .active: "Expirée, elle ne se donne plus."
        case .rotated: "Ne donnez plus cette clé\u{A0}: donnez la nouvelle."
        case .revoked: "Ne donnez plus cette clé. Qui l'a encore doit cesser de s'en servir."
        }
    }

    /// Un certificat vient d'une autorité : KeyForge n'en crée pas, et n'en change pas l'échéance.
    var canRenew: Bool { isActive && identityType != .certificate }

    /// Une identité Brocolis ne sort que dans une sauvegarde.
    var canExportPrivateKey: Bool { hasPrivateKey && identityType != .brocolis }

    /// Celles qui peuvent prendre sa place : du même type, en service et valables.
    func successors(in identities: [IdentitySummary], at date: Date = Date()) -> [IdentitySummary] {
        guard isActive else { return [] }
        return identities.filter { $0.id != id && $0.identityType == identityType && $0.state(at: date) == .inService }
    }

    /// Celles dont elle a pris la place.
    func predecessors(in identities: [IdentitySummary]) -> [IdentitySummary] {
        identities.filter { if case .rotated(_, let successor) = $0.status { successor == id } else { false } }
    }

    /// Le nom du fichier où exporter sa clé privée.
    var privateKeyFileName: String {
        let safe = name.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil)
            .map { $0.isASCII && ($0.isLetter || $0.isNumber) ? String($0) : "-" }
            .joined()
            .split(separator: "-").joined(separator: "-")
        let base = safe.isEmpty ? "cle" : String(safe.prefix(60))
        return switch identityType {
        // OpenSSH n'attend pas d'extension.
        case .ssh: "id_\(base)"
        case .certificate: "\(base).key.pem"
        case .signing, .brocolis: "\(base).ed25519.txt"
        }
    }
}

/// Une ligne de l'historique d'une identité.
struct IdentityEvent: Equatable, Sendable {
    var label: String
    var at: Date
    var symbol: String
    /// Combien de fois, pour ce qui se répète ; `at` est la dernière.
    var count = 1

    static func replaced(at date: Date) -> IdentityEvent {
        IdentityEvent(label: "Remplacée", at: date, symbol: "arrow.triangle.2.circlepath")
    }
}

extension IdentitySummary {
    /// Ce qui lui est arrivé, du plus récent au plus ancien, d'après les lignes du journal qui la citent. Le
    /// journal est borné et s'efface : la création et la fin viennent d'elle-même.
    func history(_ entries: [JournalEntry]) -> [IdentityEvent] {
        var events = [IdentityEvent(label: "Créée ou importée", at: createdAt, symbol: "sparkles")]
        var replacedAt: Date?
        switch status {
        case .active: break
        case .rotated(let at, _):
            replacedAt = at
            events.append(.replaced(at: at))
        case .revoked(let at, _): events.append(IdentityEvent(label: "Révoquée", at: at, symbol: "nosign"))
        }
        var renewals: [JournalEntry] = []
        for entry in entries {
            switch entry.kind {
            case .identityCreated, .identityRevoked: break
            // Le journal nomme pareil un remplacement et le paquet de clés renouvelé chaque semaine : une seule
            // ligne pour tous ceux-ci, qui cacheraient le reste. Seule une identité Brocolis a un tel paquet ;
            // une autre, révoquée depuis, avait été remplacée.
            case .identityRotated where entry.at == replacedAt: break
            case .identityRotated where identityType == .brocolis: renewals.append(entry)
            case .identityRotated: events.append(.replaced(at: entry.at))
            case .identityUpdated: events.append(IdentityEvent(label: "Nom ou échéance modifiés", at: entry.at, symbol: "pencil"))
            case .exported: events.append(IdentityEvent(label: "Clé privée exportée", at: entry.at, symbol: "square.and.arrow.up"))
            default: events.append(IdentityEvent(label: entry.label, at: entry.at, symbol: entry.category.symbol))
            }
        }
        if let last = renewals.map(\.at).max() {
            let count = renewals.reduce(0) { $0 + ($1.isRepetition ? Int(clamping: $1.count ?? 1) : 1) }
            events.append(IdentityEvent(label: "Paquet de clés renouvelé", at: last, symbol: "arrow.clockwise", count: count))
        }
        return events.sorted { $0.at > $1.at }
    }
}

extension [ContactSummary] {
    /// Qui prévenir quand une identité cesse de servir. `nil` : KeyForge ne connaît personne.
    var toWarn: String? {
        guard !isEmpty else { return nil }
        let few = 5, more = count > few ? " et \(counted(count - few, "autre", "autres"))" : ""
        return "À prévenir\u{A0}: \(prefix(few).map(\.name).joined(separator: ", "))\(more). KeyForge ne nomme que ceux avec qui il garde une conversation."
    }
}

/// Les identités d'une liste, rangées : en service par type, puis les anciennes.
struct IdentityGroups: Equatable {
    struct Group: Equatable, Identifiable {
        var type: IdentityType
        var identities: [IdentitySummary]
        var id: IdentityType { type }
    }

    var current: [Group]
    var former: [IdentitySummary]

    init(_ identities: [IdentitySummary]) {
        let active = identities.filter(\.isActive)
        current = [IdentityType.brocolis, .ssh, .signing, .certificate].compactMap { type in
            let own = active.filter { $0.identityType == type }
            return own.isEmpty ? nil : Group(type: type, identities: own)
        }
        former = identities.filter { !$0.isActive }
    }

    var isEmpty: Bool { current.isEmpty && former.isEmpty }
}
