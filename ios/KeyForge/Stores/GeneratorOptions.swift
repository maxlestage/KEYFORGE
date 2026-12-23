import Foundation

// Les options du générateur, telles que `AppSettings` et le coffre les gardent (JSON). Le tirage et
// l'entropie viennent du cœur ; ces types ne changent pas de forme, d'autres appareils les relisent.

enum GeneratorMode: String, CaseIterable, Codable, Identifiable, Sendable {
    case password
    case passphrase
    case pin
    case gibberish

    var id: String { rawValue }

    var title: String {
        switch self {
        case .password: "Mot de passe"
        case .passphrase: "Phrase de passe"
        case .pin: "Code PIN"
        case .gibberish: "Charabia"
        }
    }

    /// Le libellé court du sélecteur (quatre modes côte à côte).
    var shortTitle: String {
        switch self {
        case .password: "Mot de passe"
        case .passphrase: "Phrase"
        case .pin: "PIN"
        case .gibberish: "Charabia"
        }
    }

    var symbol: String {
        switch self {
        case .password: "key.fill"
        case .passphrase: "text.quote"
        case .pin: "number.square.fill"
        case .gibberish: "scribble.variable"
        }
    }
}

struct PasswordOptions: Codable, Equatable, Sendable {
    static let lengthRange = generatorLimits().passwordLength.range

    var length = 20
    var uppercase = true
    var lowercase = true
    var digits = true
    var symbols = true
    var excludeAmbiguous = false

    var recipe: SecretRecipe {
        .password(PasswordRecipe(
            length: UInt32(clamping: length), uppercase: uppercase, lowercase: lowercase, digits: digits,
            symbols: symbols, excludeAmbiguous: excludeAmbiguous
        ))
    }
}

enum PassphraseSeparator: String, CaseIterable, Codable, Identifiable, Sendable {
    case hyphen = "-"
    case dot = "."
    case underscore = "_"
    case space = " "
    case slash = "/"

    var id: String { rawValue }

    var label: String { self == .space ? "Espace" : rawValue }

    fileprivate var forCore: WordSeparator {
        switch self {
        case .hyphen: .hyphen
        case .dot: .dot
        case .underscore: .underscore
        case .space: .space
        case .slash: .slash
        }
    }
}

struct PassphraseOptions: Codable, Equatable, Sendable {
    static let wordRange = generatorLimits().passphraseWords.range

    var wordCount = 5
    var separator: PassphraseSeparator = .hyphen
    var capitalize = false
    var includeNumber = false

    var recipe: SecretRecipe {
        .passphrase(PassphraseRecipe(
            separator: separator.forCore, wordCount: UInt32(clamping: wordCount), capitalize: capitalize,
            includeNumber: includeNumber
        ))
    }
}

struct PinOptions: Codable, Equatable, Sendable {
    static let lengthRange = generatorLimits().pinLength.range

    var length = 6

    var recipe: SecretRecipe { .pin(PinRecipe(length: UInt32(clamping: length))) }
}

/// Le charabia : une suite illisible, avec en option des lettres accentuées, grecques et des
/// symboles typographiques (Unicode).
struct GibberishOptions: Codable, Equatable, Sendable {
    static let lengthRange = generatorLimits().gibberishLength.range

    var length = 24
    var unicode = true

    var recipe: SecretRecipe { .gibberish(GibberishRecipe(length: UInt32(clamping: length), unicode: unicode)) }
}

private extension Bounds {
    var range: ClosedRange<Int> { Int(min)...Int(max) }
}
