import Foundation

// Le démarrage, en règles pures : de ce que l'appareil contient à ce que l'interface propose.
// Rien n'est lu ni écrit ici ; `VaultKeeper` rassemble les faits et exécute.
//
// Une seule règle domine : un coffre qui ne s'ouvre pas n'est jamais remplacé par un coffre vide.
// Repartir de zéro est toujours un choix de l'utilisateur, et l'ancienne base est mise de côté.

/// Ce que KeyForge 1 a laissé.
struct OldParts: OptionSet, Codable, Hashable, Sendable {
    let rawValue: Int

    /// Le coffre de cet appareil.
    static let vault = OldParts(rawValue: 1)
    /// L'identité post-quantique.
    static let identity = OldParts(rawValue: 2)
    /// La copie du trousseau iCloud.
    static let cloud = OldParts(rawValue: 4)
    /// Les réglages.
    static let settings = OldParts(rawValue: 8)

    /// Ce qui n'existe que sur cet appareil.
    static let local: OldParts = [.vault, .identity]
    static let all: [OldParts] = [.vault, .identity, .cloud, .settings]

    /// Les parties présentes, une à une.
    var each: [OldParts] { Self.all.filter(contains) }

    var label: String {
        let names = each.map { part in
            switch part {
            case .vault: "le coffre de cet appareil"
            case .identity: "l'identité post-quantique"
            case .cloud: "la copie d'iCloud"
            default: "les réglages"
            }
        }
        return names.joined(separator: " et ")
    }
}

/// Ce que le compte iCloud peut rendre à cet appareil.
enum CloudCopy: Equatable, Sendable {
    case none
    /// Le compte synchronise avec KeyForge 2.
    case ready
    /// Un coffre synchronisé est là, sans sa clé : iCloud ne l'a pas encore apportée.
    case keyPending
    /// La copie de KeyForge 1, encore là.
    case keyForge1

    var isUsable: Bool { self == .ready || self == .keyForge1 }
}

/// Où en est la reprise de KeyForge 1. Rangé à côté de la base : perdu, la reprise se rejoue, sans
/// rien ajouter.
struct UpgradeProgress: Codable, Equatable, Sendable {
    /// Le lancement où la reprise a été écrite, relue et trouvée complète. Effacer l'ancien coffre
    /// attend qu'un autre lancement ait rouvert le nouveau.
    var verifiedIn: UUID?
    /// Ce que l'utilisateur a accepté de ne pas reprendre. Jamais effacé.
    var skipped: OldParts = []
    /// L'ancien coffre local et l'ancienne identité ont été effacés, ou n'ont jamais existé.
    var isRetired = false
    var sync = SyncWish.undecided

    enum SyncWish: String, Codable, Sendable {
        /// Personne n'a rien choisi ici : si KeyForge 1 synchronisait ce compte, cela continue.
        case undecided
        /// Voulue, mais pas encore active : réessayé à chaque ouverture.
        case wanted
        /// Active, ou coupée : seule la clé du trousseau iCloud le dit.
        case settled
    }
}

/// Ce qui se sait sans rien ouvrir ni demander.
struct StartupFacts: Equatable, Sendable {
    var folder: VaultFolder.Status
    var keys: KeyRing.State
    var old: OldParts = []
    var progress: UpgradeProgress?
    var cloud = CloudCopy.none
    /// Des coffres sont mis de côté.
    var hasAside = false
    /// Le retour à l'un d'eux a commencé.
    var isReturning = false

    /// Vrai si KeyForge 1 est à reprendre : jamais fait, ou son coffre est revenu après avoir été
    /// effacé (l'ancienne version a été réinstallée un moment).
    var awaitsUpgrade: Bool {
        guard let progress, progress.verifiedIn != nil else { return true }
        return progress.isRetired && !old.isDisjoint(with: .local)
    }
}

enum StartupState: Equatable, Sendable {
    /// Installation neuve : l'utilisateur choisit comment commencer.
    case fresh(CloudCopy)
    /// Mise à jour depuis KeyForge 1 : déverrouiller fait la reprise.
    case upgrade(OldParts)
    /// Un coffre fermé. Déverrouiller termine aussi ce qui avait été interrompu.
    case closed(Interruption?)
    /// Le coffre ne s'ouvre pas.
    case blocked(StartupTrouble)

    /// Ce que l'ouverture terminera d'elle-même.
    enum Interruption: Equatable, Sendable {
        case upgrade(OldParts)
        case renewal
        /// La clé de remplissage a disparu ; elle n'ouvre pas le coffre, et se remplace.
        case autofillKey
        /// Le retour à un coffre mis de côté.
        case returning
    }
}

enum StartupTrouble: Equatable, Sendable {
    /// Il y avait un coffre, sa base a disparu.
    case databaseMissing
    case databaseDamaged
    /// La base est plus ancienne que la dernière connue.
    case databaseOlder
    /// La base vient d'une version plus récente de l'app.
    case databaseNewer
    /// Il manque une clé maîtresse, ou elle est abîmée.
    case keysLost
    /// Les clés sont là, et n'ouvrent pas cette base.
    case wrongKeys
    /// La Secure Enclave ne rend pas les clés.
    case keysRefused
    /// Une source de KeyForge 1 ne se lit pas : rien n'en a été repris, rien n'a été effacé.
    case oldDataUnreadable(OldParts)
    /// Passager : trousseau verrouillé, disque plein, base déjà ouverte.
    case unavailable
}

/// Ce que l'interface propose, dans cet ordre.
enum StartupChoice: Hashable, Sendable {
    /// Commencer avec un coffre neuf.
    case start
    /// Déverrouiller, reprise ou réparation comprise.
    case unlock
    case retry
    /// Reprendre le coffre du compte. Après une panne, l'ancienne base est mise de côté.
    case resumeFromCloud
    /// Ouvrir un coffre neuf, puis y restaurer une sauvegarde.
    case restoreBackup
    /// Reprendre à nouveau le coffre de KeyForge 1, encore sur cet appareil.
    case resumeFromKeyForge1
    /// Ouvrir la base plus ancienne : ce qui a été fait depuis manque.
    case acceptOlder
    /// Faire la reprise sans cette partie de KeyForge 1, qui reste en place.
    case continueWithout(OldParts)
    /// Voir les coffres mis de côté, pour revenir à l'un d'eux.
    case showAside
    /// Mettre KeyForge à jour.
    case updateApp
    /// Partager un compte rendu sans secret (`VaultStore.diagnosis`).
    case exportReport
    /// Repartir d'un coffre vide, quand rien d'autre ne peut le remplir. À confirmer.
    case startOver

    /// Une base existante est mise de côté, et une neuve la remplace.
    var replacesVault: Bool {
        switch self {
        case .resumeFromCloud, .restoreBackup, .resumeFromKeyForge1, .startOver: true
        default: false
        }
    }

    var label: String {
        switch self {
        case .start: "Commencer"
        case .unlock: "Déverrouiller"
        case .retry: "Réessayer"
        case .resumeFromCloud: "Reprendre depuis iCloud"
        case .restoreBackup: "Restaurer une sauvegarde"
        case .resumeFromKeyForge1: "Reprendre le coffre de KeyForge 1"
        case .acceptOlder: "Ouvrir cette version plus ancienne"
        case .continueWithout(let parts): "Continuer sans \(parts.label)"
        case .showAside: "Voir les coffres mis de côté"
        case .updateApp: "Mettre KeyForge à jour"
        case .exportReport: "Partager un compte rendu"
        case .startOver: "Recommencer avec un coffre vide"
        }
    }
}

/// La suite à donner quand le cœur refuse d'ouvrir la base.
enum OpeningRemedy: Equatable, Sendable {
    /// La création avait été interrompue : la terminer, avec les mêmes clés.
    case finishCreation
    /// Un renouvellement avait abouti : ses clés neuves sont les bonnes.
    case tryRenewedKeys
    case stop(StartupTrouble)
}

enum Startup {
    static func state(_ facts: StartupFacts) -> StartupState {
        // Entre deux coffres, ce qui manque n'est pas perdu : l'ouverture remet tout à sa place.
        if facts.isReturning { return .closed(.returning) }
        switch facts.folder {
        case .missing:
            return .blocked(.databaseMissing)
        case .new:
            // Des clés dans le trousseau n'y changent rien : leur base est partie avec l'app, ou
            // n'a jamais été créée.
            return facts.old.isDisjoint(with: .local) ? .fresh(facts.cloud) : .upgrade(facts.old)
        case .present:
            switch facts.keys {
            case .absent:
                return .blocked(.keysLost)
            case .incomplete(let missing):
                return missing == [.autofill] ? .closed(.autofillKey) : .blocked(.keysLost)
            case .renewalInterrupted:
                return .closed(.renewal)
            case .ready:
                let left = facts.old.subtracting(facts.progress?.skipped ?? [])
                return .closed(facts.awaitsUpgrade && !left.isDisjoint(with: .local) ? .upgrade(left) : nil)
            }
        }
    }

    static func choices(_ state: StartupState, _ facts: StartupFacts) -> [StartupChoice] {
        switch state {
        case .fresh(let cloud):
            // Un compte synchronisé l'est sur tous ses appareils : un coffre neuf le rejoindrait.
            return cloud.isUsable ? [.resumeFromCloud, .restoreBackup] : [.start, .restoreBackup]
        case .upgrade, .closed:
            return [.unlock]
        case .blocked(let trouble):
            return choices(trouble, facts)
        }
    }

    private static func choices(_ trouble: StartupTrouble, _ facts: StartupFacts) -> [StartupChoice] {
        var others: [StartupChoice] = []
        if facts.cloud.isUsable { others.append(.resumeFromCloud) }
        if !facts.old.isDisjoint(with: .local) { others.append(.resumeFromKeyForge1) }
        // Un coffre neuf reprendrait aussitôt ces copies : il ne serait pas vide.
        let isAlone = others.isEmpty
        others.append(.restoreBackup)
        if facts.hasAside { others.append(.showAside) }
        switch trouble {
        case .databaseMissing, .databaseDamaged, .keysLost, .wrongKeys, .keysRefused:
            return [.retry] + others + [.exportReport] + (isAlone ? [.startOver] : [])
        case .databaseOlder:
            return [.acceptOlder] + others + [.exportReport]
        case .databaseNewer:
            return [.updateApp, .retry, .exportReport]
        case .oldDataUnreadable(let parts):
            // Toutes ensemble : écarter l'une sans l'autre s'arrêterait encore.
            return [.retry, .continueWithout(parts), .exportReport]
        case .unavailable:
            return [.retry, .exportReport]
        }
    }

    /// `triedRenewed` : les clés neuves d'un renouvellement interrompu ont déjà été essayées.
    static func remedy(for code: ErrorCode, keys: KeyRing.State, triedRenewed: Bool) -> OpeningRemedy {
        switch code {
        case .notCreated:
            .finishCreation
        case .wrongKey:
            keys == .renewalInterrupted && !triedRenewed ? .tryRenewedKeys : .stop(.wrongKeys)
        case .missing:
            .stop(.databaseMissing)
        case .corrupted:
            .stop(.databaseDamaged)
        case .rollback:
            .stop(.databaseOlder)
        case .newerVersion:
            .stop(.databaseNewer)
        default:
            .stop(.unavailable)
        }
    }

    /// Ce qu'une erreur empêche, quand elle ne vient pas de l'ouverture de la base.
    static func trouble(for error: any Error) -> StartupTrouble {
        switch error {
        case let error as StartupError:
            error.trouble
        case let error as KeyRingError:
            switch error {
            case .absent, .incomplete, .damaged, .invalid: .keysLost
            default: .unavailable
            }
        case let error as VaultEnclaveError:
            error == .format ? .keysLost : .keysRefused
        default:
            .unavailable
        }
    }

    /// Vrai si l'erreur dit que l'ancienne donnée est illisible, et non que l'appareil manque de
    /// place ou de réponse.
    static func isUnreadable(_ code: ErrorCode) -> Bool {
        switch code {
        case .storageFull, .io, .locked, .needsReopen, .alreadyOpen, .internal: false
        default: true
        }
    }
}

/// Un démarrage arrêté : ce qui se passe, et la phrase à montrer.
struct StartupError: LocalizedError, Equatable, Sendable {
    var trouble: StartupTrouble
    var message: String

    var errorDescription: String? { message }
}

extension StartupTrouble {
    var title: String {
        switch self {
        case .databaseMissing: "Le coffre a disparu"
        case .databaseDamaged: "Le coffre est abîmé"
        case .databaseOlder: "Le coffre est plus ancien que prévu"
        case .databaseNewer: "Une version plus récente est nécessaire"
        case .keysLost: "Les clés du coffre manquent"
        case .wrongKeys: "Ces clés n'ouvrent pas le coffre"
        case .keysRefused: "La Secure Enclave ne répond pas"
        case .oldDataUnreadable: "La reprise s'est arrêtée"
        case .unavailable: "Le coffre n'a pas pu s'ouvrir"
        }
    }

    /// Ce que l'utilisateur doit savoir avant de choisir. S'ajoute au message de l'erreur.
    var explanation: String {
        switch self {
        case .databaseMissing:
            "Cet appareil avait un coffre, et son fichier n'est plus là. Rien n'a été recréé à sa place."
        case .databaseDamaged:
            "Le fichier du coffre ne se lit plus. Il n'a pas été effacé, et sera mis de côté si vous en ouvrez un autre."
        case .databaseOlder:
            "Une ancienne copie du coffre a été remise en place. Ce que vous avez fait depuis n'y est pas."
        case .databaseNewer:
            "Ce coffre a été écrit par une version plus récente de KeyForge. Il est intact."
        case .keysLost, .wrongKeys:
            "Le fichier du coffre est là, mais le trousseau de cet appareil n'a plus de quoi l'ouvrir."
        case .keysRefused:
            "Les clés du coffre sont gardées par la Secure Enclave, qui ne les a pas rendues. Vérifiez qu'un code est défini sur cet appareil, puis réessayez."
        case .oldDataUnreadable:
            "Rien n'a été repris de KeyForge 1, et rien n'en a été effacé."
        case .unavailable:
            "Rien n'a été modifié. Réessayez dans un instant."
        }
    }
}
