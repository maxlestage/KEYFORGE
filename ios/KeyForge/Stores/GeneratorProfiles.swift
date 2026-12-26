import Foundation

// Les profils de l'utilisateur : des réglages du générateur, avec un nom. Ils ne vivent que sur cet appareil,
// et ne contiennent aucun secret tiré.

/// Les options d'un mode, dont le cœur tire un secret.
protocol SecretOptions: Codable, Equatable, Sendable {
    init()
    var recipe: SecretRecipe { get }
}

extension PasswordOptions: SecretOptions {}
extension PassphraseOptions: SecretOptions {}
extension PinOptions: SecretOptions {}
extension GibberishOptions: SecretOptions {}
extension ApiKeyOptions: SecretOptions {}
extension TokenOptions: SecretOptions {}
extension RecoveryCodesOptions: SecretOptions {}
extension UuidOptions: SecretOptions {}
extension TemplateOptions: SecretOptions {}

struct GeneratorProfile: Codable, Equatable, Identifiable, Sendable {
    let id: UUID
    var name: String
    /// Le mode, par son nom de rangement (`SecretMode.storedName`).
    private(set) var mode: String
    /// Ses options, en JSON, gardées telles quelles : un profil que cette version ne sait pas lire n'est ni
    /// perdu, ni un obstacle à la lecture des autres.
    private(set) var options: String

    init(id: UUID = UUID(), name: String, mode: SecretMode, options: some SecretOptions) {
        self.id = id
        self.name = name
        self.mode = mode.storedName
        self.options = (try? JSONEncoder().encode(options)).map { String(decoding: $0, as: UTF8.self) } ?? ""
    }

    var secretMode: SecretMode? { SecretMode(storedName: mode) }

    /// Le réglage. `nil` : il est abîmé, ou vient d'une version plus récente.
    var recipe: SecretRecipe? {
        switch secretMode {
        case .password: read(PasswordOptions.self)
        case .passphrase: read(PassphraseOptions.self)
        case .pin: read(PinOptions.self)
        case .gibberish: read(GibberishOptions.self)
        case .apiKey: read(ApiKeyOptions.self)
        case .token: read(TokenOptions.self)
        case .recoveryCodes: read(RecoveryCodesOptions.self)
        case .uuid: read(UuidOptions.self)
        case .template: read(TemplateOptions.self)
        case nil: nil
        }
    }

    /// Une option apparue depuis que le profil existe prend sa valeur d'origine.
    private func read<Options: SecretOptions>(_ type: Options.Type) -> SecretRecipe? {
        func fields(_ data: Data) -> [String: Any]? {
            (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        }
        guard let own = fields(Data(options.utf8)),
              let first = (try? JSONEncoder().encode(Options())).flatMap(fields),
              let whole = try? JSONSerialization.data(withJSONObject: Self.fill(own, from: first))
        else { return nil }
        return (try? JSONDecoder().decode(type, from: whole))?.recipe
    }

    private static func fill(_ own: [String: Any], from first: [String: Any]) -> [String: Any] {
        first.merging(own) { first, own in
            guard let first = first as? [String: Any], let own = own as? [String: Any] else { return own }
            return fill(own, from: first)
        }
    }
}

extension SecretMode {
    var title: String { secretModes().first { $0.mode == self }?.title ?? "" }
}

extension SecretRecipe {
    var mode: SecretMode {
        switch self {
        case .password: .password
        case .passphrase: .passphrase
        case .pin: .pin
        case .gibberish: .gibberish
        case .apiKey: .apiKey
        case .token: .token
        case .recoveryCodes: .recoveryCodes
        case .uuid: .uuid
        case .template: .template
        }
    }

    /// Ce qu'elle règle, en une phrase.
    var summary: String {
        switch self {
        case .password(let recipe):
            return PasswordOptions(recipe).summary(length: Int(recipe.length))
        case .passphrase(let recipe):
            let extras = [recipe.capitalize ? "des majuscules" : nil, recipe.includeNumber ? "un chiffre" : nil].compactMap { $0 }
            return counted(Int(recipe.wordCount), "mot", "mots")
                + (extras.isEmpty ? "." : ", avec \(extras.joined(separator: " et ")).")
        case .pin(let recipe):
            return counted(Int(recipe.length), "chiffre", "chiffres") + "."
        case .gibberish(let recipe):
            return counted(Int(recipe.length), "caractère", "caractères") + (recipe.unicode ? ", avec Unicode." : ", sans Unicode.")
        case .apiKey(let recipe):
            return (recipe.prefix.isEmpty ? "" : "«\u{A0}\(recipe.prefix)\u{A0}», puis ")
                + counted(Int(recipe.length), "caractère", "caractères") + "\u{A0}: \(recipe.alphabet.label.lowercased())."
        case .token(let recipe):
            return counted(Int(recipe.bytes), "octet", "octets") + " en \(recipe.encoding.label.lowercased())."
        case .recoveryCodes(let recipe):
            return counted(Int(recipe.count), "code", "codes") + " de \(recipe.groups * recipe.groupLength) caractères."
        case .uuid(let recipe):
            return "\(recipe.count) UUID, \(recipe.version.label.lowercased())."
        case .template(let recipe):
            return "Modèle «\u{A0}\(recipe.pattern)\u{A0}»."
        }
    }
}
