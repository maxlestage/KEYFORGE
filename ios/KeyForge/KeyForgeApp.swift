import SwiftUI

@main
struct KeyForgeApp: App {
    @UIApplicationDelegateAdaptor private var delegate: AppDelegate
    @State private var settings: AppSettings
    @State private var vault: VaultStore
    @State private var generator: GeneratorModel
    @State private var toasts = ToastCenter()
    /// Celle de toutes les fenêtres : active tant que l'une l'est.
    @Environment(\.scenePhase) private var scenePhase

    init() {
        WorkFolder.clean()
        let settings = AppSettings()
        _settings = State(initialValue: settings)
        _vault = State(initialValue: VaultStore(settings: settings))
        _generator = State(initialValue: GeneratorModel(settings: settings))
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(settings)
                .environment(vault)
                .environment(generator)
                .environment(toasts)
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
