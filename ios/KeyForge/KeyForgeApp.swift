import SwiftUI

@main
struct KeyForgeApp: App {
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
