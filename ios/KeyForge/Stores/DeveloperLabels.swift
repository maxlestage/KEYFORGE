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

/// « 3 janvier 2027 », d'un seul tenant.
private func day(_ date: Date) -> String {
    date.formatted(date: .long, time: .omitted).replacingOccurrences(of: " ", with: "\u{A0}")
}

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

    /// Ce qu'on dit d'un rythme choisi : sans lui, l'échéance de la valeur rappelle encore.
    static func confirmation(_ days: UInt32?, expiresAt: Date?) -> String {
        days == nil && expiresAt == nil ? "Plus de rappel" : "Rythme enregistré"
    }
}

/// Les dates à proposer pour l'échéance d'une valeur, ou d'une identité.
enum ExpiryChoice {
    /// Demain : le cœur refuse une date passée.
    static var earliest: Date { Date().addingTimeInterval(86_400) }
    static var usual: Date { Date().addingTimeInterval(90 * 86_400) }
    /// Celle d'une identité : un an.
    static var nextYear: Date { Date().addingTimeInterval(365 * 86_400) }

    /// D'où part sa saisie : l'échéance en place, ou demain si elle est passée.
    static func start(from current: Date?) -> Date { current.map { max($0, earliest) } ?? usual }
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
        case .token: "Jeton"
        case .hexToken: "Jeton hexadécimal"
        case .password: "Lettres et chiffres"
        case .apiKey: "Clé d'API à préfixe"
        case .uuid: "UUID"
        }
    }

    /// Ce que règle le curseur. `nil` : ce format n'a qu'une taille.
    var size: (title: String, unit: String, range: ClosedRange<Int>, usual: Int)? {
        switch self {
        case .token, .hexToken: ("Octets aléatoires", "octets", TokenOptions.bytesRange, 32)
        case .password: ("Longueur", "caractères", PasswordOptions.lengthRange, 32)
        case .apiKey: ("Partie aléatoire", "caractères", ApiKeyOptions.lengthRange, 40)
        case .uuid: nil
        }
    }

    /// Aucune n'a de caractère à échapper dans un fichier `.env` ou un terminal. `prefix` ne sert qu'à la
    /// clé d'API.
    func recipe(size: Int, prefix: String) -> SecretRecipe {
        switch self {
        case .token: .token(TokenRecipe(encoding: .base64Url, bytes: UInt32(clamping: size)))
        case .hexToken: .token(TokenRecipe(encoding: .hex, bytes: UInt32(clamping: size)))
        case .password: .password(PasswordRecipe(length: UInt32(clamping: size), symbols: false))
        case .apiKey: .apiKey(ApiKeyRecipe(alphabet: .alphanumeric, prefix: prefix, length: UInt32(clamping: size)))
        case .uuid: .uuid(UuidRecipe(version: .v4))
        }
    }
}

/// La valeur d'un secret, saisie ou tirée ici. Changer un réglage en tire une autre.
struct ForgedValue {
    private static let prefixLimit = 32
    private static let usualPrefix = "key_"

    var format = ForgedValueFormat.token {
        didSet { size = format.size?.usual ?? 0 }
    }
    var size = 32 {
        didSet { draw() }
    }
    var prefix = ForgedValue.usualPrefix {
        // Un champ de texte réécrit parfois le même texte.
        didSet { if prefix != oldValue { draw() } }
    }
    var value: SecretString = ""
    private var drawn: SecretString?
    /// Pourquoi le dernier réglage n'a rien donné : la valeur est restée celle d'avant.
    private(set) var problem: String?

    init() {}

    /// Vrai tant que personne n'a touché à la valeur tirée : ses réglages n'écrasent jamais une saisie.
    var isDrawn: Bool { !value.isEmpty && value == drawn }

    /// Vrai si la valeur peut servir. Un réglage refusé ne fait pas passer l'ancienne pour la sienne.
    var isReady: Bool { !value.isEmpty && !(isDrawn && problem != nil) }

    mutating func draw(_ format: ForgedValueFormat) {
        // Un autre format reprend sa taille habituelle, et tire.
        if format == self.format { draw() } else { self.format = format }
    }

    mutating func draw() {
        guard format != .apiKey || Self.isSafe(prefix) else {
            // La valeur a été modifiée à la main : le champ d'un préfixe refusé n'est plus à l'écran.
            guard isDrawn else { return prefix = Self.usualPrefix }
            problem = "Préfixe refusé\u{A0}: lettres sans accent, chiffres, «\u{A0}_\u{A0}» et «\u{A0}-\u{A0}», \(Self.prefixLimit) caractères au plus."
            return
        }
        do {
            value = try forgeSecret(recipe: format.recipe(size: size, prefix: prefix)).value
            (drawn, problem) = (value, nil)
        } catch {
            problem = error.localizedDescription
        }
    }

    /// Plus strict que le cœur, qui accepte tout caractère visible : un guillemet ou un « # » casserait un
    /// fichier `.env`.
    private static func isSafe(_ prefix: String) -> Bool {
        prefix.utf8.count <= prefixLimit && prefix.allSatisfy { VariableName.allows($0) || $0 == "-" }
    }
}

/// Le nom d'une variable, selon la règle du cœur : lettres sans accent, chiffres et « _ ».
enum VariableName {
    static func allows(_ character: Character) -> Bool {
        character == "_" || character.isASCII && (character.isLetter || character.isNumber)
    }

    static func isValid(_ name: String) -> Bool {
        guard let first = name.first else { return false }
        return !first.isNumber && name.allSatisfy(allows)
    }

    /// Un nom possible, d'après un texte libre : « Clé Stripe » donne `CLE_STRIPE`.
    static func suggestion(from text: String) -> String {
        let plain = text.trimmingCharacters(in: .whitespacesAndNewlines)
            .folding(options: .diacriticInsensitive, locale: nil)
            .uppercased()
        let name = String(plain.map { allows($0) ? $0 : "_" })
        return name.first?.isNumber == true ? "_" + name : name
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
