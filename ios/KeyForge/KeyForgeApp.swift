import SwiftUI

@main
struct KeyForgeApp: App {
    @UIApplicationDelegateAdaptor private var delegate: AppDelegate
    @State private var settings: AppSettings
    @State private var vault: VaultStore
    @State private var generator: GeneratorModel
    @State private var toasts = ToastCenter()
    @State private var reminderTap: ReminderTap
    /// Celle de toutes les fenêtres : active tant que l'une l'est.
    @Environment(\.scenePhase) private var scenePhase

    init() {
        WorkFolder.clean()
        #if DEBUG
        let test = InterfaceTest()
        let settings = AppSettings(defaults: test?.defaults ?? .standard)
        let services = test?.services ?? VaultKeeper.Services()
        #else
        let settings = AppSettings()
        let services = VaultKeeper.Services()
        #endif
        let tap = ReminderTap()
        _reminderTap = State(initialValue: tap)
        _settings = State(initialValue: settings)
        _vault = State(initialValue: VaultStore(settings: settings, services: services, reminders: SystemReminders(tap: tap)))
        _generator = State(initialValue: GeneratorModel(settings: settings))
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(settings)
                .environment(vault)
                .environment(generator)
                .environment(toasts)
                .environment(reminderTap)
                .preferredColorScheme(settings.appearance.colorScheme)
                .tint(.ember)
        }
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .background:
                vault.enterBackground()
                // L'historique de la session quitte la mémoire.
                generator.clearHistory()
            case .active:
                Task { await vault.enterForeground() }
            default:
                break
            }
        }
    }
}

/// Ce qu'iOS ne demande qu'au délégué de l'app.
final class AppDelegate: NSObject, UIApplicationDelegate {
    /// Un clavier tiers avec accès complet lit et peut envoyer ce qui se tape. iOS impose déjà le sien dans un
    /// champ masqué, pas dans une note ni dans un secret montré. L'extension de remplissage n'a pas ce délégué.
    func application(
        _ application: UIApplication,
        shouldAllowExtensionPointIdentifier extensionPointIdentifier: UIApplication.ExtensionPointIdentifier
    ) -> Bool {
        extensionPointIdentifier != .keyboard || !AppSettings.refusesKeyboards()
    }
}

private extension AppAppearance {
    /// `nil` : l'app suit le système.
    var colorScheme: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }
}

#if DEBUG
/// L'app lancée par les tests d'interface (KeyForgeUITests), avec `-KeyForgeEssaiInterface <nom>` : un
/// coffre, des réglages et un trousseau à part, vides sous un nom neuf, retrouvés sous le même. Le
/// verrouillage biométrique y est coupé, personne n'étant là pour répondre à iOS.
///
/// Jamais dans l'app livrée : `scripts/valider-archive.sh` refuse une archive où ce nom se trouve.
private struct InterfaceTest {
    let defaults: UserDefaults
    let services: VaultKeeper.Services

    init?() {
        guard let name = UserDefaults.standard.string(forKey: "KeyForgeEssaiInterface"),
              let defaults = UserDefaults(suiteName: "com.maxlestage.KeyForge.essai.\(name)")
        else { return nil }
        defaults.set(false, forKey: AppSettings.Keys.biometricLock)
        self.defaults = defaults

        func items(_ part: String) -> KeychainItems {
            KeychainItems(service: "com.maxlestage.KeyForge.essai.\(name).\(part)")
        }
        var old = KeyForge1Store()
        old.vault = items("ancien-coffre")
        old.keys = items("ancienne-cle")
        old.identity = items("ancienne-identite")
        old.cloud = LegacyCloudVault(vault: items("ancien-icloud"), key: items("ancienne-cle-icloud"))
        old.cloudSettings = items("anciens-reglages")
        old.defaults = defaults
        services = VaultKeeper.Services(
            ring: KeyRing(own: items("cles"), shared: items("cles-partagees")),
            folder: {
                let support = try VaultFolder.standard().url.deletingLastPathComponent()
                return VaultFolder(url: support.appendingPathComponent("Essai-\(name)/KeyForge", isDirectory: true))
            },
            exchange: AutoFillExchange(items: items("remplissage")),
            cloud: CloudSync(items: items("icloud"), keys: items("cle-icloud")), old: old
        )
    }
}
#endif
