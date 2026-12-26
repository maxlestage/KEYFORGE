import Foundation
import Observation

/// L'apparence de l'app : celle du système, ou toujours la même.
enum AppAppearance: String, CaseIterable, Identifiable, Sendable {
    case system, light, dark

    var id: String { rawValue }

    var label: String {
        switch self {
        case .system: "Système"
        case .light: "Clair"
        case .dark: "Sombre"
        }
    }
}

/// Les réglages. Aucun secret.
///
/// Cinq sont propres à l'appareil et ne vivent qu'ici : verrouillage biométrique, claviers tiers,
/// rappels, apparence, accueil. Les autres appartiennent au coffre, qui les partage entre les appareils : la politique
/// de confidentialité, et les six préférences de `SharedPreference`. Ce qui en est gardé ici est une
/// copie, pour servir coffre fermé : le générateur, le presse-papiers et l'écran la suivent.
///
/// Une préférence changée coffre fermé est notée, et `VaultStore` la verse à l'ouverture suivante.
@MainActor
@Observable
final class AppSettings {
    /// Les noms de KeyForge 1, que la reprise relit.
    enum Keys {
        static let biometricLock = "settings.biometricLock"
        static let clipboardExpiry = "settings.clipboardExpiry"
        static let haptics = "settings.haptics"
        static let defaultMode = "settings.defaultMode"
        static let onboardingDone = "settings.onboardingDone"
        static let refusesKeyboards = "settings.refusesKeyboards"
        /// Les ouvertures refusées pas encore inscrites au journal du coffre.
        static let unlockRefusals = "settings.unlockRefusals"
        static let appearance = "settings.appearance"
        static let reminders = "settings.reminders"
        static let passwordOptions = "generator.passwordOptions"
        static let passphraseOptions = "generator.passphraseOptions"
        static let pinOptions = "generator.pinOptions"
        static let gibberishOptions = "generator.gibberishOptions"
        static let policy = "settings.policy"
        /// Les préférences pas encore versées dans le coffre.
        static let pending = "settings.pending"
        /// Les identifiants retrouvés dont l'utilisateur a déjà vu la proposition.
        static let seenCopies = "settings.seenCopies"
    }

    private let defaults: UserDefaults
    /// Appelée quand une préférence partagée change ici.
    @ObservationIgnored var onSharedChange: (@MainActor () -> Void)?
    /// Vrai pendant qu'une valeur venue du coffre est appliquée : ce n'est pas un choix d'ici.
    @ObservationIgnored private var isAdopting = false

    // MARK: Propres à l'appareil

    /// Ne le changer que par `VaultStore.setBiometricLock`, qui déplace aussi les clés.
    var biometricLock: Bool {
        didSet { defaults.set(biometricLock, forKey: Keys.biometricLock) }
    }

    /// Seul le clavier d'iOS sert dans KeyForge. Ne le changer que par `VaultStore.setKeyboardRefusal`.
    var refusesKeyboards: Bool {
        didSet { defaults.set(refusesKeyboards, forKey: Keys.refusesKeyboards) }
    }

    /// Le même, pour `AppDelegate`, qu'iOS interroge hors de toute vue.
    nonisolated static func refusesKeyboards(in defaults: UserDefaults = .standard) -> Bool {
        defaults.object(forKey: Keys.refusesKeyboards) as? Bool ?? true
    }

    /// Un nombre, gardé ici : l'app fermée après des essais refusés, l'ouverture suivante les inscrit au journal.
    var unlockRefusals: UInt64 {
        get { UInt64(clamping: defaults.integer(forKey: Keys.unlockRefusals)) }
        set { defaults.set(Int(clamping: newValue), forKey: Keys.unlockRefusals) }
    }

    var onboardingDone: Bool {
        didSet { defaults.set(onboardingDone, forKey: Keys.onboardingDone) }
    }

    var appearance: AppAppearance {
        didSet { defaults.set(appearance.rawValue, forKey: Keys.appearance) }
    }

    /// Les rappels d'échéance, par les notifications d'iOS. Ne le changer que par `VaultStore.setReminders`, qui
    /// demande l'autorisation, et les programme ou les retire.
    var reminders: Bool {
        didSet { defaults.set(reminders, forKey: Keys.reminders) }
    }

    /// Ceux qu'il a remis à plus tard, ou repris. Part avec l'app : réinstallée, elle les propose de nouveau.
    var seenCopies: Set<UUID> {
        get { Set((defaults.stringArray(forKey: Keys.seenCopies) ?? []).compactMap(UUID.init(uuidString:))) }
        set { defaults.set(newValue.map(\.uuidString).sorted(), forKey: Keys.seenCopies) }
    }

    // MARK: Partagés

    /// La dernière politique lue dans le coffre. La changer : `VaultStore.setPolicy`.
    private(set) var policy: PrivacyPolicy

    var haptics: Bool {
        didSet {
            defaults.set(haptics, forKey: Keys.haptics)
            changed(.haptics)
        }
    }

    /// Le mode du générateur à l'ouverture de l'app.
    var defaultMode: SecretMode {
        didSet {
            defaults.set(defaultMode.storedName, forKey: Keys.defaultMode)
            changed(.generatorMode)
        }
    }

    /// Augmente quand le coffre apporte d'autres options au générateur : les relire
    /// (`GeneratorModel.reloadOptions`).
    private(set) var optionsRevision = 0

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        biometricLock = defaults.object(forKey: Keys.biometricLock) as? Bool ?? true
        refusesKeyboards = Self.refusesKeyboards(in: defaults)
        onboardingDone = defaults.bool(forKey: Keys.onboardingDone)
        appearance = AppAppearance(rawValue: defaults.string(forKey: Keys.appearance) ?? "") ?? .system
        reminders = defaults.bool(forKey: Keys.reminders)
        haptics = defaults.object(forKey: Keys.haptics) as? Bool ?? true
        defaultMode = SecretMode(storedName: defaults.string(forKey: Keys.defaultMode) ?? "") ?? .password
        policy = defaults.string(forKey: Keys.policy).flatMap { try? readPolicy(json: $0) }
            ?? Self.firstPolicy(defaults)
    }

    /// La politique avant toute ouverture : celle par défaut, avec le délai du presse-papiers choisi
    /// dans KeyForge 1. « Jamais » (0) n'existe plus, et devient le délai le plus long.
    private static func firstPolicy(_ defaults: UserDefaults) -> PrivacyPolicy {
        var policy = privacyLevels()[0].policy
        let bounds = privacySettings().first { $0.setting == .clipboardClear }
        if let old = defaults.object(forKey: Keys.clipboardExpiry) as? Int,
           let shortest = bounds?.minSeconds, let longest = bounds?.maxSeconds {
            policy.clipboardClear = old <= 0 ? longest : min(max(UInt32(clamping: old), shortest), longest)
        }
        return policy
    }

    /// Les options du générateur, en JSON.
    func load<T: Decodable>(_ type: T.Type, key: String) -> T? {
        guard let data = defaults.data(forKey: key) else { return nil }
        return try? JSONDecoder().decode(type, from: data)
    }

    /// Des options relues sans changement ne sont pas réécrites : elles repartiraient vers les
    /// autres appareils, sans ce qu'une version plus récente y a ajouté.
    func store<T: Codable & Equatable>(_ value: T, key: String) {
        guard load(T.self, key: key) != value, let data = try? JSONEncoder().encode(value) else { return }
        defaults.set(data, forKey: key)
        if let preference = SharedPreference.allCases.first(where: { $0.key == key }) { changed(preference) }
    }

    // MARK: Le coffre

    func adopt(_ policy: PrivacyPolicy) {
        if policy != self.policy { self.policy = policy }
        defaults.set(try? writePolicy(policy: policy), forKey: Keys.policy)
    }

    /// Prend ce que le coffre contient, et rend ce qu'il faut y verser : les préférences changées
    /// ici depuis, et celles que le coffre n'a jamais eues.
    func reconcile(_ stored: [SharedPreference: String]) -> [SharedPreference: String] {
        let pending = self.pending
        var missing: [SharedPreference: String] = [:]
        for preference in SharedPreference.allCases {
            let own = text(preference)
            if let value = stored[preference], !pending.contains(preference) {
                if value != own { adopt(value, preference) }
            } else if let own, own != stored[preference] {
                missing[preference] = own
            } else {
                settle(preference)
            }
        }
        return missing
    }

    /// Les préférences changées ici, pas encore versées dans le coffre.
    var unsaved: [SharedPreference: String] {
        pending.reduce(into: [:]) { $0[$1] = text($1) }
    }

    /// Ces valeurs sont dans le coffre. Une valeur changée entre-temps reste à verser.
    func markSaved(_ values: [SharedPreference: String]) {
        for (preference, value) in values where text(preference) == value { settle(preference) }
    }

    private var pending: Set<SharedPreference> {
        let names = defaults.stringArray(forKey: Keys.pending) ?? []
        return Set(SharedPreference.allCases.filter { names.contains($0.key) })
    }

    private func changed(_ preference: SharedPreference) {
        guard !isAdopting else { return }
        defaults.set(pending.union([preference]).map(\.key).sorted(), forKey: Keys.pending)
        onSharedChange?()
    }

    private func settle(_ preference: SharedPreference) {
        guard pending.contains(preference) else { return }
        defaults.set(pending.subtracting([preference]).map(\.key).sorted(), forKey: Keys.pending)
    }

    /// La valeur d'ici telle que le coffre la garde. `nil` : jamais choisie.
    private func text(_ preference: SharedPreference) -> String? {
        switch preference {
        case .haptics:
            (defaults.object(forKey: preference.key) as? Bool).map { $0 ? "true" : "false" }
        case .generatorMode:
            defaults.string(forKey: preference.key)
        default:
            defaults.data(forKey: preference.key).map { String(decoding: $0, as: UTF8.self) }
        }
    }

    /// Une valeur illisible, d'une version plus récente peut-être, est laissée au coffre.
    private func adopt(_ value: String, _ preference: SharedPreference) {
        isAdopting = true
        defer { isAdopting = false }
        switch preference {
        case .haptics:
            if let value = Bool(value) { haptics = value }
        case .generatorMode:
            if let mode = SecretMode(storedName: value) { defaultMode = mode }
        default:
            defaults.set(Data(value.utf8), forKey: preference.key)
            optionsRevision += 1
        }
    }
}

private extension SharedPreference {
    /// Son nom dans `UserDefaults`.
    var key: String {
        switch self {
        case .haptics: AppSettings.Keys.haptics
        case .generatorMode: AppSettings.Keys.defaultMode
        case .passwordOptions: AppSettings.Keys.passwordOptions
        case .passphraseOptions: AppSettings.Keys.passphraseOptions
        case .pinOptions: AppSettings.Keys.pinOptions
        case .gibberishOptions: AppSettings.Keys.gibberishOptions
        }
    }
}
