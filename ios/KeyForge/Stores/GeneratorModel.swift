import Foundation
import Observation

/// L'état du générateur : les options de chaque mode et le secret affiché. Le cœur tire et mesure ;
/// l'app marche aussi coffre fermé.
@MainActor
@Observable
final class GeneratorModel {
    var mode: SecretMode {
        didSet { if mode != oldValue, !isApplying { regenerate() } }
    }

    var password: PasswordOptions {
        didSet { optionsChanged(password, key: AppSettings.Keys.passwordOptions, mode: .password) }
    }

    var passphrase: PassphraseOptions {
        didSet { optionsChanged(passphrase, key: AppSettings.Keys.passphraseOptions, mode: .passphrase) }
    }

    var pin: PinOptions {
        didSet { optionsChanged(pin, key: AppSettings.Keys.pinOptions, mode: .pin) }
    }

    var gibberish: GibberishOptions {
        didSet { optionsChanged(gibberish, key: AppSettings.Keys.gibberishOptions, mode: .gibberish) }
    }

    // Ceux-ci restent sur l'appareil : KeyForge 1, avec qui les autres sont partagés, ne les a pas.

    var apiKey: ApiKeyOptions {
        didSet { optionsChanged(apiKey, key: Keys.apiKey, mode: .apiKey) }
    }

    var token: TokenOptions {
        didSet { optionsChanged(token, key: Keys.token, mode: .token) }
    }

    var recoveryCodes: RecoveryCodesOptions {
        didSet { optionsChanged(recoveryCodes, key: Keys.recoveryCodes, mode: .recoveryCodes) }
    }

    var uuid: UuidOptions {
        didSet { optionsChanged(uuid, key: Keys.uuid, mode: .uuid) }
    }

    var template: TemplateOptions {
        didSet { optionsChanged(template, key: Keys.template, mode: .template) }
    }

    /// Vide seulement si le cœur n'a rien pu tirer.
    private(set) var secret = ForgedSecret(value: "", mode: .password, strength: strengthOf(bits: 0))
    /// Pourquoi le cœur refuse la recette : un modèle ou un préfixe à corriger. `secret` est alors celui
    /// d'avant, à ne plus proposer.
    private(set) var problem: String?
    /// Augmente à chaque nouveau secret : anime l'écran.
    private(set) var generation = 0
    /// Les secrets précédents de cette session : en mémoire seulement, oubliés en arrière-plan.
    private(set) var history: [ForgedSecret] = []

    /// Les réglages que l'utilisateur a gardés, dans l'ordre où il les a créés.
    private(set) var profiles: [GeneratorProfile] {
        didSet { settings.store(profiles, key: Keys.profiles) }
    }

    private enum Keys {
        static let profiles = "generator.profiles"
        static let apiKey = "generator.apiKeyOptions"
        static let token = "generator.tokenOptions"
        static let recoveryCodes = "generator.recoveryCodesOptions"
        static let uuid = "generator.uuidOptions"
        static let template = "generator.templateOptions"
    }

    private let settings: AppSettings
    /// Le temps de régler un mode entier : un seul tirage à la fin.
    @ObservationIgnored private var isApplying = false

    init(settings: AppSettings) {
        self.settings = settings
        mode = settings.defaultMode
        password = settings.load(PasswordOptions.self, key: AppSettings.Keys.passwordOptions) ?? PasswordOptions()
        passphrase = settings.load(PassphraseOptions.self, key: AppSettings.Keys.passphraseOptions)
            ?? PassphraseOptions()
        pin = settings.load(PinOptions.self, key: AppSettings.Keys.pinOptions) ?? PinOptions()
        gibberish = settings.load(GibberishOptions.self, key: AppSettings.Keys.gibberishOptions)
            ?? GibberishOptions()
        apiKey = settings.load(ApiKeyOptions.self, key: Keys.apiKey) ?? ApiKeyOptions()
        token = settings.load(TokenOptions.self, key: Keys.token) ?? TokenOptions()
        recoveryCodes = settings.load(RecoveryCodesOptions.self, key: Keys.recoveryCodes) ?? RecoveryCodesOptions()
        uuid = settings.load(UuidOptions.self, key: Keys.uuid) ?? UuidOptions()
        template = settings.load(TemplateOptions.self, key: Keys.template) ?? TemplateOptions()
        profiles = settings.load([GeneratorProfile].self, key: Keys.profiles) ?? []
        regenerate()
    }

    /// Forge un secret. `record` : garder le précédent dans l'historique de la session, sauf quand
    /// une option se règle, qui en tire un à chaque cran.
    func regenerate(record: Bool = true) {
        let forged: ForgedSecret
        do {
            forged = try forgeSecret(recipe: recipe)
            problem = nil
        } catch {
            problem = error.localizedDescription
            return
        }
        if record, !secret.value.isEmpty {
            history.insert(secret, at: 0)
            if history.count > 20 { history.removeLast(history.count - 20) }
        }
        secret = forged
        generation += 1
    }

    /// Les options du mode affiché.
    private var options: any SecretOptions {
        switch mode {
        case .password: password
        case .passphrase: passphrase
        case .pin: pin
        case .gibberish: gibberish
        case .apiKey: apiKey
        case .token: token
        case .recoveryCodes: recoveryCodes
        case .uuid: uuid
        case .template: template
        }
    }

    private var recipe: SecretRecipe { options.recipe }

    // MARK: Profils

    /// Garde le réglage affiché. Sans nom, il prend celui du mode.
    func saveProfile(named name: String) {
        let name = name.trimmed
        profiles.append(GeneratorProfile(name: name.isEmpty ? mode.title : name, mode: mode, options: options))
    }

    /// Un nom vide laisse l'ancien.
    func renameProfile(_ id: UUID, to name: String) {
        guard let index = profiles.firstIndex(where: { $0.id == id }), !name.trimmed.isEmpty else { return }
        profiles[index].name = name.trimmed
    }

    /// Remplace le réglage d'un profil par celui qui est affiché.
    func updateProfile(_ id: UUID) {
        guard let index = profiles.firstIndex(where: { $0.id == id }) else { return }
        profiles[index] = GeneratorProfile(id: id, name: profiles[index].name, mode: mode, options: options)
    }

    func deleteProfile(_ id: UUID) { profiles.removeAll { $0.id == id } }

    /// Règle le générateur d'après une recette prête, un profil par exemple, et tire un secret.
    func apply(_ recipe: SecretRecipe) {
        isApplying = true
        switch recipe {
        case .password(let recipe): (password, mode) = (PasswordOptions(recipe), .password)
        case .passphrase(let recipe): (passphrase, mode) = (PassphraseOptions(recipe), .passphrase)
        case .pin(let recipe): (pin, mode) = (PinOptions(length: Int(recipe.length)), .pin)
        case .gibberish(let recipe):
            (gibberish, mode) = (GibberishOptions(length: Int(recipe.length), unicode: recipe.unicode), .gibberish)
        case .apiKey(let recipe):
            apiKey = ApiKeyOptions(alphabet: recipe.alphabet, prefix: recipe.prefix, length: Int(recipe.length))
            mode = .apiKey
        case .token(let recipe):
            (token, mode) = (TokenOptions(encoding: recipe.encoding, bytes: Int(recipe.bytes)), .token)
        case .recoveryCodes(let recipe):
            recoveryCodes = RecoveryCodesOptions(
                alphabet: recipe.alphabet, count: Int(recipe.count), groups: Int(recipe.groups),
                groupLength: Int(recipe.groupLength)
            )
            mode = .recoveryCodes
        case .uuid(let recipe):
            uuid = UuidOptions(
                version: recipe.version, count: Int(recipe.count), uppercase: recipe.uppercase,
                hyphens: recipe.hyphens
            )
            mode = .uuid
        case .template(let recipe):
            template = TemplateOptions(pattern: recipe.pattern, excludeAmbiguous: recipe.excludeAmbiguous)
            mode = .template
        }
        isApplying = false
        regenerate()
    }

    /// Choisit le mode à l'ouverture de l'app, et le montre aussitôt. Celui qu'un autre appareil apporte
    /// attend le lancement suivant : il ne change pas le mode sous les yeux.
    func setDefaultMode(_ mode: SecretMode) {
        settings.defaultMode = mode
        self.mode = mode
    }

    /// Vrai si les réglages sont exactement ceux de cette recette.
    func matches(_ recipe: SecretRecipe) -> Bool { self.recipe == recipe }

    /// Reprend les options rangées (arrivées du coffre : `AppSettings.optionsRevision`).
    func reloadOptions() {
        let stored = (
            settings.load(PasswordOptions.self, key: AppSettings.Keys.passwordOptions),
            settings.load(PassphraseOptions.self, key: AppSettings.Keys.passphraseOptions),
            settings.load(PinOptions.self, key: AppSettings.Keys.pinOptions),
            settings.load(GibberishOptions.self, key: AppSettings.Keys.gibberishOptions)
        )
        if let value = stored.0, value != password { password = value }
        if let value = stored.1, value != passphrase { passphrase = value }
        if let value = stored.2, value != pin { pin = value }
        if let value = stored.3, value != gibberish { gibberish = value }
    }

    func clearHistory() {
        history.removeAll()
    }

    private func optionsChanged<T: Codable & Equatable>(_ value: T, key: String, mode changed: SecretMode) {
        settings.store(value, key: key)
        if mode == changed, !isApplying { regenerate(record: false) }
    }
}
