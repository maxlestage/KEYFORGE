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

/// The user's preferences, kept in `UserDefaults` (never a secret).
///
/// With iCloud sync (`BrocolisVault.isSyncEnabled`), the shared preferences also travel
/// between the account's devices, through one iCloud Keychain item: the newest change
/// wins. The biometric lock, the appearance and the onboarding stay per device.
@MainActor
@Observable
final class AppSettings {
    enum Keys {
        static let biometricLock = "settings.biometricLock"
        static let clipboardExpiry = "settings.clipboardExpiry"
        static let haptics = "settings.haptics"
        static let defaultMode = "settings.defaultMode"
        static let onboardingDone = "settings.onboardingDone"
        static let appearance = "settings.appearance"
        static let passwordOptions = "generator.passwordOptions"
        static let passphraseOptions = "generator.passphraseOptions"
        static let pinOptions = "generator.pinOptions"
        static let gibberishOptions = "generator.gibberishOptions"
        /// When the shared preferences last changed (here or on another device).
        static let changedAt = "settings.changedAt"
    }

    /// The preferences shared between devices.
    static let syncedKeys = [
        Keys.clipboardExpiry, Keys.haptics, Keys.defaultMode,
        Keys.passwordOptions, Keys.passphraseOptions, Keys.pinOptions, Keys.gibberishOptions,
    ]

    private let defaults: UserDefaults
    private let cloud: KeychainStore?
    /// True while preferences from another device are being applied: not a local change.
    @ObservationIgnored private var applying = false
    @ObservationIgnored private var pushTask: Task<Void, Never>?

    var biometricLock: Bool {
        didSet { defaults.set(biometricLock, forKey: Keys.biometricLock) }
    }

    var clipboardExpiry: ClipboardExpiry {
        didSet {
            defaults.set(clipboardExpiry.rawValue, forKey: Keys.clipboardExpiry)
            changed()
        }
    }

    var haptics: Bool {
        didSet {
            defaults.set(haptics, forKey: Keys.haptics)
            changed()
        }
    }

    var defaultMode: GeneratorMode {
        didSet {
            defaults.set(defaultMode.rawValue, forKey: Keys.defaultMode)
            changed()
        }
    }

    var onboardingDone: Bool {
        didSet { defaults.set(onboardingDone, forKey: Keys.onboardingDone) }
    }

    /// Propre à l'appareil, comme le réglage clair ou sombre d'iOS.
    var appearance: AppAppearance {
        didSet { defaults.set(appearance.rawValue, forKey: Keys.appearance) }
    }

    /// `cloud`: where the shared preferences are kept in the iCloud Keychain; `nil` in
    /// the tests, which must not touch the account's keychain.
    init(
        defaults: UserDefaults = .standard,
        cloud: KeychainStore? = KeychainStore(service: "com.maxlestage.KeyForge.settings", account: "icloud", synchronizable: true)
    ) {
        self.defaults = defaults
        self.cloud = cloud
        biometricLock = defaults.object(forKey: Keys.biometricLock) as? Bool ?? true
        // 30 seconds until the user chooses otherwise ("never" is stored as 0).
        clipboardExpiry = defaults.object(forKey: Keys.clipboardExpiry) == nil
            ? .seconds30
            : ClipboardExpiry(rawValue: defaults.integer(forKey: Keys.clipboardExpiry)) ?? .seconds30
        haptics = defaults.object(forKey: Keys.haptics) as? Bool ?? true
        defaultMode = GeneratorMode(rawValue: defaults.string(forKey: Keys.defaultMode) ?? "") ?? .password
        onboardingDone = defaults.bool(forKey: Keys.onboardingDone)
        appearance = AppAppearance(rawValue: defaults.string(forKey: Keys.appearance) ?? "") ?? .system
    }

    /// Generator options are remembered between launches.
    func load<T: Decodable>(_ type: T.Type, key: String) -> T? {
        guard let data = defaults.data(forKey: key) else { return nil }
        return try? JSONDecoder().decode(type, from: data)
    }

    func store<T: Encodable>(_ value: T, key: String) {
        guard let data = try? JSONEncoder().encode(value), defaults.data(forKey: key) != data else { return }
        defaults.set(data, forKey: key)
        changed()
    }

    // MARK: iCloud

    /// The shared preferences as they travel: each value in property-list form.
    struct Snapshot: Codable, Equatable {
        var changedAt: Date
        var values: [String: Data]
    }

    func snapshot() -> Snapshot {
        var values: [String: Data] = [:]
        for key in Self.syncedKeys {
            if let object = defaults.object(forKey: key),
               let data = try? PropertyListSerialization.data(fromPropertyList: object, format: .binary, options: 0) {
                values[key] = data
            }
        }
        return Snapshot(changedAt: defaults.object(forKey: Keys.changedAt) as? Date ?? .distantPast, values: values)
    }

    /// Applies preferences from another device when they are newer than the local ones.
    /// `true` when something changed (the generator then reloads its options).
    @discardableResult
    func apply(_ remote: Snapshot) -> Bool {
        let local = snapshot()
        guard remote.changedAt > local.changedAt, remote.values != local.values else { return false }
        applying = true
        defer { applying = false }
        for (key, data) in remote.values where Self.syncedKeys.contains(key) {
            if let object = try? PropertyListSerialization.propertyList(from: data, options: [], format: nil) {
                defaults.set(object, forKey: key)
            }
        }
        defaults.set(remote.changedAt, forKey: Keys.changedAt)
        clipboardExpiry = ClipboardExpiry(rawValue: defaults.integer(forKey: Keys.clipboardExpiry)) ?? clipboardExpiry
        haptics = defaults.object(forKey: Keys.haptics) as? Bool ?? haptics
        defaultMode = GeneratorMode(rawValue: defaults.string(forKey: Keys.defaultMode) ?? "") ?? defaultMode
        return true
    }

    /// With iCloud sync: takes the other devices' newer preferences, or shares these
    /// when they are the newest. `true` when preferences were taken from iCloud.
    @discardableResult
    func syncWithCloud() -> Bool {
        guard let cloud, BrocolisVault().isSyncEnabled() else { return false }
        let remote = (try? cloud.load()).flatMap { try? JSONDecoder().decode(Snapshot.self, from: $0) }
        if let remote, apply(remote) { return true }
        let local = snapshot()
        if remote == nil || local.changedAt > remote!.changedAt, let data = try? JSONEncoder().encode(local) {
            try? cloud.save(data)
        }
        return false
    }

    /// A local change of a shared preference: dated, then shared a moment later (a
    /// slider being dragged sends one update, not one per step).
    private func changed() {
        guard !applying else { return }
        defaults.set(Date(), forKey: Keys.changedAt)
        guard cloud != nil else { return }
        pushTask?.cancel()
        pushTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
            self?.syncWithCloud()
        }
    }
}
