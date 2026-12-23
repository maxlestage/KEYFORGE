import Foundation

// Ce que les écrans du module Développeur disent du cœur, et ce qu'ils décident sans rien dessiner.

extension RotationState {
    /// L'échéance, s'il y en a une.
    var due: Date? {
        switch self {
        case .unscheduled: nil
        case .upToDate(let due), .dueSoon(let due), .overdue(let due): due
        }
    }

    /// Vrai s'il faut s'en occuper.
    var isPressing: Bool {
        switch self {
        case .unscheduled, .upToDate: false
        case .dueSoon, .overdue: true
        }
    }

    var label: String {
        switch self {
        case .unscheduled: "Sans échéance"
        case .upToDate(let due): "À jour jusqu'au \(day(due))"
        case .dueSoon(let due): "À renouveler avant le \(day(due))"
        case .overdue(let due): "En retard depuis le \(day(due))"
        }
    }

    var symbol: String {
        switch self {
        case .unscheduled: "calendar"
        case .upToDate: "checkmark.circle.fill"
        case .dueSoon: "clock.badge.exclamationmark.fill"
        case .overdue: "exclamationmark.triangle.fill"
        }
    }
}

private func day(_ date: Date) -> String { date.formatted(date: .long, time: .omitted) }

extension DueSecret {
    /// Le même état que celui de l'environnement.
    var rotation: RotationState { overdue ? .overdue(due: due) : .dueSoon(due: due) }
}

/// Tous les combien de jours renouveler.
enum RotationPeriod {
    /// Les périodes à proposer, et celle en vigueur. `nil` : jamais.
    static func choices(current: UInt32?) -> [UInt32?] {
        [nil] + Set([30, 60, 90, 180, 365] + [current].compactMap { $0 }).sorted()
    }

    static func label(_ days: UInt32?) -> String {
        switch days {
        case nil: "Jamais"
        case 1: "Chaque jour"
        case 365: "Tous les ans"
        case let days?: "Tous les \(days) jours"
        }
    }
}

extension DotenvIssue {
    /// « Ligne 3 : pas de signe égal ».
    var label: String {
        let problem = switch kind {
        case .missingEquals: "pas de signe égal"
        case .invalidKey: "nom de variable refusé"
        case .unterminatedQuote: "guillemet jamais refermé"
        case .textAfterQuote: "texte après le guillemet fermant"
        case .invalidValue: "valeur trop longue ou illisible"
        case .duplicateKey(let key, let first):
            "«\u{A0}\(key)\u{A0}» déjà défini ligne \(first)\u{A0}: la dernière valeur compte"
        }
        return "Ligne \(line)\u{A0}: \(problem)"
    }
}

extension SkippedVariable {
    var label: String {
        let why = switch reason {
        case .emptyValue: "valeur vide"
        case .invalidKey: "nom impossible pour une variable"
        case .invalidValue: "valeur impossible pour une variable"
        case .superseded: "une entrée plus récente porte ce nom"
        }
        return "\(name)\u{A0}: \(why)"
    }
}

extension DotenvChanges {
    var isEmpty: Bool { created.isEmpty && updated.isEmpty }

    /// « 3 secrets ajoutés, 1 renouvelé ».
    var summary: String {
        var parts: [String] = []
        if !created.isEmpty { parts.append(counted(created.count, "secret ajouté", "secrets ajoutés")) }
        if !updated.isEmpty { parts.append(counted(updated.count, "secret renouvelé", "secrets renouvelés")) }
        return parts.isEmpty ? "Rien à changer" : parts.joined(separator: ", ")
    }
}

extension TestSecretKind {
    var label: String {
        switch self {
        case .apiKey: "Clé d'API de test"
        case .token: "Jeton de test"
        case .webhook: "Secret de webhook de test"
        case .password: "Mot de passe de test"
        }
    }
}

/// Une valeur que KeyForge tire lui-même, pour un secret que l'on choisit.
enum ForgedValueFormat: String, CaseIterable, Identifiable, Sendable {
    case token, hexToken, password, apiKey, uuid

    var id: Self { self }

    var label: String {
        switch self {
        case .token: "Jeton de 32 octets"
        case .hexToken: "Jeton hexadécimal"
        case .password: "32 lettres et chiffres"
        case .apiKey: "Clé d'API à préfixe"
        case .uuid: "UUID"
        }
    }

    /// Aucune n'a de caractère à échapper dans un fichier `.env` ou un terminal.
    var recipe: SecretRecipe {
        switch self {
        case .token: .token(TokenRecipe(encoding: .base64Url, bytes: 32))
        case .hexToken: .token(TokenRecipe(encoding: .hex, bytes: 32))
        case .password: .password(PasswordRecipe(length: 32, symbols: false))
        case .apiKey: .apiKey(ApiKeyRecipe(alphabet: .alphanumeric))
        case .uuid: .uuid(UuidRecipe(version: .v4))
        }
    }
}

extension ProjectSummary {
    var secretCount: Int { environments.reduce(0) { $0 + $1.secrets } }

    /// « 3 environnements · 12 secrets ».
    var contents: String {
        counted(environments.count, "environnement", "environnements") + " · "
            + counted(secretCount, "secret", "secrets")
    }

    /// Les deux environnements à comparer d'abord : les plus fournis, dans l'ordre du projet.
    var firstComparison: (left: String, right: String)? {
        guard environments.count > 1 else { return nil }
        let ranks = environments.indices.sorted {
            (environments[$1].secrets, $0) < (environments[$0].secrets, $1)
        }
        let pair = ranks.prefix(2).sorted()
        return (environments[pair[0]].name, environments[pair[1]].name)
    }
}

extension EnvironmentComparison {
    var isEmpty: Bool {
        missingRight.isEmpty && missingLeft.isEmpty && different.isEmpty && identical.isEmpty
    }
}
