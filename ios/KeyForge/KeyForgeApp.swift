import SwiftUI

@main
struct KeyForgeApp: App {
    @State private var settings: AppSettings
    @State private var vault = VaultStore()
    @State private var generator: GeneratorModel
    @State private var toasts = ToastCenter()
    @State private var identity = IdentityStore()

    init() {
        let settings = AppSettings()
        _settings = State(initialValue: settings)
        _generator = State(initialValue: GeneratorModel(settings: settings))
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(settings)
                .environment(vault)
                .environment(generator)
                .environment(toasts)
                .environment(identity)
                .preferredColorScheme(settings.appearance.colorScheme)
                .tint(.ember)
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
