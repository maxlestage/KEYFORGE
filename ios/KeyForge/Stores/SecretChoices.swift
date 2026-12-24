import Foundation

// Les modes du générateur que KeyForge 1 n'avait pas : clé d'API, jeton, codes de secours, UUID, modèle.
// Leurs options ne vivent que sur cet appareil ; les quatre modes d'origine voyagent avec le coffre
// (`GeneratorOptions`).

/// Une énumération du cœur, rangée par le nom de ses cas.
protocol NamedChoice: CaseIterable, Hashable, Sendable {
    var label: String { get }
}

extension NamedChoice {
    fileprivate var storedName: String { String(describing: self) }
}

@propertyWrapper
struct Stored<Value: NamedChoice>: Codable, Equatable, Sendable {
    var wrappedValue: Value

    init(wrappedValue: Value) {
        self.wrappedValue = wrappedValue
    }

    init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        let name = try container.decode(String.self)
        guard let value = Value.allCases.first(where: { $0.storedName == name }) else {
            throw DecodingError.dataCorruptedError(in: container, debugDescription: "choix inconnu")
        }
        wrappedValue = value
    }

    func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(wrappedValue.storedName)
    }
}

extension KeyAlphabet: NamedChoice {
    var label: String {
        switch self {
        case .alphanumeric: "Lettres et chiffres"
        case .lowercaseAlphanumeric: "Minuscules et chiffres"
        case .hex: "Hexadécimal"
        case .base32: "Base32"
        case .base64Url: "Base64 pour adresses"
        }
    }
}

extension TokenEncoding: NamedChoice {
    var label: String {
        switch self {
        case .hex: "Hexadécimal"
        case .base64Url: "Base64 pour adresses"
        case .base64: "Base64"
        case .base32: "Base32"
        }
    }
}

extension CodeAlphabet: NamedChoice {
    var label: String {
        switch self {
        case .readable: "Lettres et chiffres"
        case .digits: "Chiffres seuls"
        }
    }
}

extension UuidVersion: NamedChoice {
    var label: String {
        switch self {
        case .v4: "Version 4"
        case .v7: "Version 7"
        }
    }
}

/// Un préfixe lisible, puis une partie aléatoire.
struct ApiKeyOptions: Codable, Equatable, Sendable {
    static let lengthRange = generatorLimits().apiKeyLength.closed

    @Stored var alphabet = KeyAlphabet.alphanumeric
    var prefix = "key_"
    var length = 40

    var recipe: SecretRecipe {
        .apiKey(ApiKeyRecipe(alphabet: alphabet, prefix: prefix, length: UInt32(clamping: length)))
    }
}

/// Des octets aléatoires, écrits en texte.
struct TokenOptions: Codable, Equatable, Sendable {
    static let bytesRange = generatorLimits().tokenBytes.closed

    @Stored var encoding = TokenEncoding.base64Url
    var bytes = 32

    var recipe: SecretRecipe { .token(TokenRecipe(encoding: encoding, bytes: UInt32(clamping: bytes))) }
}

/// Des codes à usage unique, un par ligne.
struct RecoveryCodesOptions: Codable, Equatable, Sendable {
    static let countRange = generatorLimits().recoveryCodes.closed
    static let groupsRange = generatorLimits().recoveryGroups.closed
    static let groupLengthRange = generatorLimits().recoveryGroupLength.closed

    @Stored var alphabet = CodeAlphabet.readable
    var count = 10
    var groups = 2
    var groupLength = 5

    var recipe: SecretRecipe {
        .recoveryCodes(RecoveryCodesRecipe(
            alphabet: alphabet, count: UInt32(clamping: count), groups: UInt32(clamping: groups),
            groupLength: UInt32(clamping: groupLength)
        ))
    }
}

/// Des UUID, un par ligne.
struct UuidOptions: Codable, Equatable, Sendable {
    static let countRange = generatorLimits().uuidCount.closed

    @Stored var version = UuidVersion.v4
    var count = 1
    var uppercase = false
    var hyphens = true

    var recipe: SecretRecipe {
        .uuid(UuidRecipe(version: version, count: UInt32(clamping: count), uppercase: uppercase, hyphens: hyphens))
    }
}

extension UuidOptions {
    /// Les réglages d'avant ne portaient que la version.
    init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.init(
            version: try container.decode(Stored<UuidVersion>.self, forKey: .version).wrappedValue,
            count: try container.decodeIfPresent(Int.self, forKey: .count) ?? 1,
            uppercase: try container.decodeIfPresent(Bool.self, forKey: .uppercase) ?? false,
            hyphens: try container.decodeIfPresent(Bool.self, forKey: .hyphens) ?? true
        )
    }
}

/// Ce que tire chaque caractère d'un modèle réglé aux curseurs ; sa valeur est son écriture pour le cœur.
enum TemplateDraw: String, Codable, NamedChoice {
    case upperOrDigit = "X"
    case lowerOrDigit = "x"
    case letterOrDigit = "*"
    case upper = "A"
    case lower = "a"
    case digit = "9"
    case hex = "h"
    case symbol = "#"
    case any = "?"

    var label: String {
        switch self {
        case .upperOrDigit: "Majuscules et chiffres"
        case .lowerOrDigit: "Minuscules et chiffres"
        case .letterOrDigit: "Lettres et chiffres"
        case .upper: "Majuscules"
        case .lower: "Minuscules"
        case .digit: "Chiffres"
        case .hex: "Hexadécimal"
        case .symbol: "Symboles"
        case .any: "Tous les caractères"
        }
    }
}

/// Des groupes réguliers : `XXXXX-XXXXX`.
struct TemplateGroups: Codable, Equatable, Sendable {
    // Au plus 199 caractères : le cœur en accepte 256.
    static let countRange = 1...8
    static let lengthRange = 1...24

    var count = 4
    var length = 5
    var draw = TemplateDraw.upperOrDigit
    var separator = PassphraseSeparator.hyphen

    var pattern: String {
        Array(repeating: String(repeating: draw.rawValue, count: length), count: count)
            .joined(separator: separator.rawValue)
    }
}

extension TemplateGroups {
    /// Les groupes qu'écrit ce modèle ; `nil` s'il n'est pas régulier.
    init?(pattern: String) {
        guard let draw = pattern.first.flatMap({ TemplateDraw(rawValue: String($0)) }) else { return nil }
        let mark = pattern.first { String($0) != draw.rawValue }
        let separator = mark.flatMap { PassphraseSeparator(rawValue: String($0)) } ?? .hyphen
        let parts = pattern.components(separatedBy: separator.rawValue)
        self.init(count: parts.count, length: parts[0].count, draw: draw, separator: separator)
        guard Self.countRange ~= count, Self.lengthRange ~= length, self.pattern == pattern else { return nil }
    }
}

/// Un modèle : des groupes réglés aux curseurs, ou écrit par l'utilisateur (`AAA-999-xxxx`).
struct TemplateOptions: Codable, Equatable, Sendable {
    /// Ce que chaque caractère d'un modèle tire, tel que le cœur le lit.
    static let legend: [(symbol: String, meaning: String)] = [
        ("A", "une majuscule"), ("a", "une minuscule"), ("9", "un chiffre"),
        ("X", "une majuscule ou un chiffre"), ("x", "une minuscule ou un chiffre"),
        ("*", "une lettre ou un chiffre"), ("h", "un chiffre hexadécimal"), ("#", "un symbole"),
        ("?", "n'importe quel caractère"), ("{n}", "répète n fois ce qui précède"),
        ("\\", "écrit tel quel le caractère suivant"),
    ]

    var groups = TemplateGroups()
    /// Le modèle écrit à la main, gardé quand on revient aux curseurs.
    var written = ""
    /// Écrire part des groupes affichés, plutôt que d'un champ vide. Laissés tels quels, ils ne comptent
    /// pas pour un modèle écrit : la fois d'après repart des groupes du moment.
    var isWritten = false {
        didSet {
            if isWritten {
                if written.isEmpty { written = groups.pattern }
            } else if written == groups.pattern {
                written = ""
            }
        }
    }
    var excludeAmbiguous = true

    var pattern: String { isWritten ? written : groups.pattern }

    var recipe: SecretRecipe {
        .template(TemplateRecipe(pattern: pattern, excludeAmbiguous: excludeAmbiguous))
    }
}

extension TemplateOptions {
    /// Un modèle régulier se règle aux curseurs ; un autre reste tel qu'il est écrit.
    init(pattern: String, excludeAmbiguous: Bool = true) {
        if let groups = TemplateGroups(pattern: pattern) {
            self.init(groups: groups, excludeAmbiguous: excludeAmbiguous)
        } else {
            self.init(written: pattern, isWritten: true, excludeAmbiguous: excludeAmbiguous)
        }
    }

    private enum FormerKeys: String, CodingKey { case pattern, excludeAmbiguous }

    /// Les réglages d'avant les curseurs ne portaient que le modèle.
    init(from decoder: any Decoder) throws {
        let former = try decoder.container(keyedBy: FormerKeys.self)
        if let pattern = try former.decodeIfPresent(String.self, forKey: .pattern) {
            self.init(pattern: pattern, excludeAmbiguous: try former.decode(Bool.self, forKey: .excludeAmbiguous))
            return
        }
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.init(
            groups: try container.decode(TemplateGroups.self, forKey: .groups),
            written: try container.decode(String.self, forKey: .written),
            isWritten: try container.decode(Bool.self, forKey: .isWritten),
            excludeAmbiguous: try container.decode(Bool.self, forKey: .excludeAmbiguous)
        )
    }
}

private extension Bounds {
    var closed: ClosedRange<Int> { Int(min)...Int(max) }
}

// MARK: - Des recettes du cœur vers les options

extension PasswordOptions {
    init(_ recipe: PasswordRecipe) {
        self.init(
            length: Int(recipe.length), uppercase: recipe.uppercase, lowercase: recipe.lowercase,
            digits: recipe.digits, symbols: recipe.symbols, excludeAmbiguous: recipe.excludeAmbiguous
        )
    }
}

extension PassphraseOptions {
    init(_ recipe: PassphraseRecipe) {
        let separator: PassphraseSeparator = switch recipe.separator {
        case .hyphen: .hyphen
        case .dot: .dot
        case .underscore: .underscore
        case .space: .space
        case .slash: .slash
        }
        self.init(
            wordCount: Int(recipe.wordCount), separator: separator, capitalize: recipe.capitalize,
            includeNumber: recipe.includeNumber
        )
    }
}

// MARK: - Les modes

extension GeneratorMode {
    /// Le même mode, dans la liste complète du cœur.
    var secretMode: SecretMode {
        switch self {
        case .password: .password
        case .passphrase: .passphrase
        case .pin: .pin
        case .gibberish: .gibberish
        }
    }
}

extension SecretMode {
    /// Son nom dans la préférence partagée. Les quatre premiers sont ceux de KeyForge 1 ; une version qui
    /// ne connaît pas les autres garde son propre mode. Ces noms ne changent pas.
    var storedName: String {
        switch self {
        case .password: "password"
        case .passphrase: "passphrase"
        case .pin: "pin"
        case .gibberish: "gibberish"
        case .apiKey: "apiKey"
        case .token: "token"
        case .recoveryCodes: "recoveryCodes"
        case .uuid: "uuid"
        case .template: "template"
        }
    }

    init?(storedName: String) {
        guard let mode = Self.allCases.first(where: { $0.storedName == storedName }) else { return nil }
        self = mode
    }

    var symbol: String {
        switch self {
        case .password: "key.fill"
        case .passphrase: "text.quote"
        case .pin: "number.square.fill"
        case .gibberish: "scribble.variable"
        case .apiKey: "curlybraces"
        case .token: "circle.hexagongrid.fill"
        case .recoveryCodes: "lifepreserver.fill"
        case .uuid: "barcode"
        case .template: "rectangle.and.pencil.and.ellipsis"
        }
    }
}

extension SecretProfile {
    var symbol: String {
        switch self {
        case .website: "globe"
        case .developer: "terminal.fill"
        case .administrator: "crown.fill"
        case .apiKey: "curlybraces"
        case .temporaryCode: "timer"
        case .passphrase: "text.quote"
        }
    }
}

// MARK: - Ranger un secret forgé

extension ForgedSecret {
    /// Vrai si le secret ouvre un compte : il se range comme un identifiant. Les autres sont une clé
    /// d'API ou des codes de secours.
    var isForLogin: Bool {
        switch mode {
        case .password, .passphrase, .pin, .gibberish: true
        case .apiKey, .token, .recoveryCodes, .uuid, .template: false
        }
    }

    /// L'entrée à créer. `name` : le nom technique de la clé.
    func payload(name: String, service: String) throws -> Payload {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let service = service.trimmingCharacters(in: .whitespacesAndNewlines)
        if isForLogin { return .login(Login(password: value)) }
        if mode == .recoveryCodes {
            return .recovery(RecoveryCodes(service: service, codes: try readRecoveryCodes(text: value)))
        }
        return .apiSecret(ApiSecret(name: name, value: value, service: service))
    }
}
