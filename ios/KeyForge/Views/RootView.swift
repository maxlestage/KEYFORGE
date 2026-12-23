import SwiftUI

/// The boot screen at launch, then onboarding on the first launch or the app; a privacy
/// screen hides everything as soon as the app is not in the foreground.
struct RootView: View {
    @Environment(AppSettings.self) private var settings
    @Environment(VaultStore.self) private var vault
    @Environment(GeneratorModel.self) private var generator
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.scenePhase) private var scenePhase
    @State private var incomingCode: IncomingOneTimeCode?
    /// Vrai le temps de l'écran de démarrage, à chaque lancement de l'app.
    @State private var booting = true

    /// Ce que KeyForge a amorcé au lancement, vérifié pour de bon.
    private var bootSteps: [BootStep] {
        let random = BrocolisHasard.bytes(16) != BrocolisHasard.bytes(16)
        let words = generator.words.words.count
        let vaultOK = vault.errorMessage == nil
        return [
            BootStep(id: 0, symbol: "dice.fill", label: "Hasard Brocolis 🥦", status: random ? "prêt" : "en panne", ok: random),
            BootStep(id: 1, symbol: "text.quote", label: "Liste de mots", status: "\(words) mots", ok: words > 0),
            BootStep(
                id: 2, symbol: "lock.shield.fill", label: "Coffre",
                status: vaultOK ? (vault.isSealed ? "scellé" : "vide") : "à vérifier", ok: vaultOK
            ),
            BootStep(
                id: 3, symbol: vault.isSyncEnabled ? "icloud.fill" : "cpu.fill", label: "Clé du coffre",
                status: vault.isSyncEnabled ? "trousseau iCloud"
                    : (vault.isEnclaveProtected ? "Secure Enclave" : (vault.isSealed ? "trousseau" : "à créer"))
            ),
        ]
    }

    /// Au lancement et au retour dans l'app : l'état de la synchronisation iCloud (un autre
    /// appareil a pu l'activer) et les réglages changés sur un autre appareil.
    private func syncFromCloud() {
        vault.refreshStatus()
        if settings.syncWithCloud() { generator.reloadOptions() }
    }

    var body: some View {
        ZStack {
            if booting {
                BootView(steps: bootSteps) {
                    withAnimation(.easeOut(duration: 0.4)) { booting = false }
                }
                .transition(.opacity.combined(with: .scale(scale: 1.12)))
                .zIndex(30)
            } else if settings.onboardingDone {
                MainShell()
                    .transition(.opacity.combined(with: .scale(scale: 1.04)))
            } else {
                OnboardingView {
                    withAnimation(.spring(response: 0.7, dampingFraction: 0.85)) {
                        settings.onboardingDone = true
                    }
                }
                .transition(.opacity)
            }

            if scenePhase != .active {
                PrivacyOverlay()
                    .transition(.opacity)
                    .zIndex(10)
            }
        }
        .overlay(alignment: .top) {
            if let toast = toasts.current {
                ToastView(toast: toast)
                    .padding(.top, 8)
                    .transition(.move(edge: .top).combined(with: .opacity))
                    .id(toast.id)
                    .zIndex(20)
            }
        }
        .animation(.easeInOut(duration: 0.2), value: scenePhase)
        // Un lien ou un QR code de configuration d'un code de validation, ouvert par iOS
        // (KeyForge choisi dans « Configurer les codes dans »).
        .onOpenURL { url in
            if let code = TOTP(uri: url.absoluteString) {
                incomingCode = IncomingOneTimeCode(generator: code)
            } else {
                toasts.show("Ce lien de code de validation est illisible", symbol: "exclamationmark.triangle.fill")
            }
        }
        .sheet(item: $incomingCode) { incoming in
            OneTimeCodeSetupView(generator: incoming.generator)
        }
        .task { syncFromCloud() }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { syncFromCloud() }
            if phase == .background {
                // The decrypted entries and the session history leave memory.
                vault.lock()
                generator.clearHistory()
            }
        }
    }
}

/// Shown in the app switcher and whenever the app is inactive.
struct PrivacyOverlay: View {
    var body: some View {
        ZStack {
            Rectangle().fill(.ultraThinMaterial)
            Color.ink.opacity(0.6)
            VStack(spacing: 14) {
                LogoMark(size: 84, animated: false)
                Text("KeyForge")
                    .font(.title2.weight(.bold))
                    .foregroundStyle(Color.textPrimary)
            }
        }
        .ignoresSafeArea()
        .accessibilityHidden(true)
    }
}

// MARK: - Navigation

/// Les destinations de l'app, dans l'ordre où elles sont présentées : les onglets de
/// l'iPhone et la barre latérale de l'iPad viennent toutes deux de cette liste.
enum AppDestination: String, CaseIterable, Identifiable, Hashable {
    case generator, vault, analyzer, settings

    var id: Self { self }

    var title: String {
        switch self {
        case .generator: "Générer"
        case .vault: "Coffre"
        case .analyzer: "Analyse"
        case .settings: "Réglages"
        }
    }

    var symbol: String {
        switch self {
        case .generator: "wand.and.stars"
        case .vault: "lock.shield.fill"
        case .analyzer: "gauge.with.needle.fill"
        case .settings: "gearshape.fill"
        }
    }

    /// L'écran de la destination, le même sur iPhone et sur iPad.
    @MainActor @ViewBuilder
    var screen: some View {
        switch self {
        case .generator: GeneratorView()
        case .vault: VaultView()
        case .analyzer: AnalyzerView()
        case .settings: SettingsView()
        }
    }
}

/// La coquille de l'app : des onglets sur iPhone, une barre latérale sur iPad. Elle dépend
/// de l'appareil et non de la largeur : dans une fenêtre d'iPad étroite, la barre latérale
/// se replie d'elle-même, sans refermer l'écran ni la saisie en cours.
struct MainShell: View {
    var body: some View {
        if UIDevice.current.userInterfaceIdiom == .pad {
            SidebarShell()
        } else {
            TabShell()
        }
    }
}

private struct TabShell: View {
    @State private var destination: AppDestination = .generator

    var body: some View {
        TabView(selection: $destination) {
            ForEach(AppDestination.allCases) { item in
                item.screen
                    .tabItem { Label(item.title, systemImage: item.symbol) }
                    .tag(item)
            }
        }
        .onChange(of: destination) { _, _ in Haptics.selection() }
    }
}

private struct SidebarShell: View {
    /// La ligne choisie. iOS la vide quand on revient à la liste, dans une fenêtre étroite.
    @State private var selection: AppDestination? = .generator
    /// L'écran affiché : le dernier choisi.
    @State private var destination: AppDestination = .generator
    @State private var columns: NavigationSplitViewVisibility = .automatic
    @State private var compactColumn: NavigationSplitViewColumn = .detail

    var body: some View {
        NavigationSplitView(columnVisibility: $columns, preferredCompactColumn: $compactColumn) {
            List(selection: $selection) {
                ForEach(AppDestination.allCases) { item in
                    NavigationLink(value: item) {
                        Label(item.title, systemImage: item.symbol)
                    }
                }
            }
            .navigationTitle("KeyForge")
        } detail: {
            destination.screen
        }
        .onChange(of: selection) { _, new in
            guard let new else { return }
            destination = new
            Haptics.selection()
        }
    }
}
