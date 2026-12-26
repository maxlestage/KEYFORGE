import SwiftUI

/// La coquille de l'app : cinq onglets sur iPhone, une barre latérale sur iPad. Elle dépend de l'appareil et
/// non de la largeur : dans une fenêtre d'iPad étroite, la barre latérale se replie, sans refermer l'écran ni
/// la saisie en cours.
struct MainShell: View {
    @Environment(AppNavigation.self) private var navigation
    @Environment(ToastCenter.self) private var toasts

    var body: some View {
        @Bindable var navigation = navigation
        let isPad = UIDevice.current.userInterfaceIdiom == .pad
        Group {
            if isPad { SidebarShell() } else { TabShell() }
        }
        .onAppear { navigation.hasSidebar = isPad }
        .background { ShellShortcuts(destinations: isPad ? AppDestination.sidebar : AppDestination.tabs) }
        .sheet(item: $navigation.sheet) { sheet in
            switch sheet {
            case .newItem(let kind, let template, let home): NewItemView(kind: kind, template: template, home: home)
            case .editItem(let item): ItemEditorView(item: item) { toasts.show("Modifications enregistrées") }
            case .newSecret(let project, let environment): AddSecretView(project: project, environment: environment)
            case .renewSecret(let id, let name): RenewSecretView(id: id, name: name)
            case .send: SendEncryptedView()
            case .backUp: BackupView(mode: .exporting)
            case .verifyBackup: VerifyBackupView()
            case .restore: BackupView(mode: .importing)
            }
        }
    }
}

private struct TabShell: View {
    @Environment(AppNavigation.self) private var navigation

    var body: some View {
        @Bindable var navigation = navigation
        TabView(selection: $navigation.destination) {
            ForEach(AppDestination.tabs) { destination in
                DestinationScreen(destination: destination)
                    .tabItem { Label(destination.title, systemImage: destination.symbol) }
                    .tag(destination)
            }
        }
        .onChange(of: navigation.destination) { Haptics.selection() }
    }
}

/// L'écran d'une destination, avec sa pile de navigation : le même sur iPhone et sur iPad.
struct DestinationScreen: View {
    let destination: AppDestination
    @Environment(AppNavigation.self) private var navigation

    var body: some View {
        switch destination {
        case .home: HomeView { navigation.open($0) }
        case .vault: VaultView()
        case .generator: GeneratorView()
        case .tools: ToolsView()
        case .settings: SettingsView { navigation.open($0) }
        case .tool(let tool): NavigationStack { ToolScreen(tool: tool).sidebarButton() }
        }
    }
}

// MARK: - iPad

/// La barre latérale à côté de l'écran quand la fenêtre est large, par-dessus sinon.
struct SidebarShell: View {
    @Environment(AppNavigation.self) private var navigation
    @Environment(AppSettings.self) private var settings
    @Environment(VaultStore.self) private var vault
    @Environment(GeneratorModel.self) private var generator
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ScaledMetric(relativeTo: .body) private var scaledWidth: CGFloat = 270
    @State private var width: CGFloat = 0
    /// Le choix de l'utilisateur, quand il y a la place.
    @State private var isBeside = true
    /// Par-dessus l'écran, le temps de choisir.
    @State private var isOver = false

    /// Assez large pour que l'écran garde deux colonnes à côté de la barre.
    private static let roomy: CGFloat = 1_000
    private var fitsBeside: Bool { width >= Self.roomy }

    var body: some View {
        HStack(spacing: 0) {
            if fitsBeside, isBeside {
                sidebar.transition(.move(edge: .leading))
                Divider().overlay(Color.line).ignoresSafeArea()
            }
            ScreenKeeper(destination: navigation.destination, isLocked: !vault.showsContent) { destination in
                // Une vue d'UIKit ne transmet pas l'environnement.
                DestinationScreen(destination: destination)
                    .environment(navigation)
                    .environment(settings)
                    .environment(vault)
                    .environment(generator)
                    .environment(toasts)
                    .environment(\.scenePhase, scenePhase)
                    .environment(\.toggleSidebar, toggle)
                    .tint(.ember)
            }
            .ignoresSafeArea()
            .accessibilityHidden(isOver)
        }
        .overlay(alignment: .leading) {
            if isOver { drawer }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { new in
            width = new
            if new >= Self.roomy { isOver = false }
        }
        .onChange(of: navigation.destination) {
            Haptics.selection()
            close()
        }
    }

    private var sidebar: some View {
        // Dans une fenêtre étroite, il reste de quoi toucher l'écran pour refermer la barre.
        AppSidebar(close: close).frame(width: min(scaledWidth, 420, max(width - 56, 240)))
    }

    private var drawer: some View {
        ZStack(alignment: .leading) {
            Button(action: close) { Color.ink.opacity(0.65).ignoresSafeArea() }
                .buttonStyle(.plain)
                .accessibilityLabel("Fermer la barre latérale")
                .transition(.opacity)
            sidebar.transition(.move(edge: .leading))
        }
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityAction(.escape, close)
    }

    private func toggle() {
        withAnimation(reduceMotion ? nil : .snappy) {
            if fitsBeside { isBeside.toggle() } else { isOver.toggle() }
        }
    }

    private func close() {
        withAnimation(reduceMotion ? nil : .snappy) { isOver = false }
    }
}

/// Toutes les destinations, les outils dépliés.
private struct AppSidebar: View {
    /// Referme une barre posée par-dessus l'écran.
    let close: () -> Void
    @Environment(AppNavigation.self) private var navigation

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                LogoMark(size: 34, animated: false)
                Text("KeyForge")
                    .font(.title3.weight(.bold))
                    .foregroundStyle(Color.textPrimary)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 14)
            List {
                Section { rows([.home, .vault, .generator]) }
                Section {
                    rows(AppTool.allCases.map(AppDestination.tool))
                } header: {
                    Text("Outils").formNote()
                }
                Section { rows([.settings]) }
            }
            .listStyle(.sidebar)
            .scrollContentBackground(.hidden)
        }
        .background(Color.ink.ignoresSafeArea())
    }

    private func rows(_ destinations: [AppDestination]) -> some View {
        ForEach(destinations) { destination in
            SidebarRow(destination: destination, isChosen: navigation.destination == destination) {
                // Toucher la ligne déjà choisie referme la barre.
                if navigation.destination == destination { close() }
                navigation.destination = destination
            }
        }
    }
}

private struct SidebarRow: View {
    let destination: AppDestination
    let isChosen: Bool
    let choose: () -> Void

    var body: some View {
        Button(action: choose) {
            Label {
                Text(destination.title).foregroundStyle(Color.textPrimary)
            } icon: {
                Image(systemName: destination.symbol).foregroundStyle(Color.ember)
            }
            .fontWeight(isChosen ? .semibold : .regular)
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .hoverEffect()
        .listRowBackground(
            RoundedRectangle(cornerRadius: 12, style: .continuous).fill(isChosen ? Color.surfaceHigh : Color.clear)
        )
        .accessibilityAddTraits(isChosen ? .isSelected : [])
    }
}

/// Garde chaque écran déjà ouvert, avec son état, et n'en montre qu'un : ce que fait la barre d'onglets d'iOS.
/// Un écran caché quitte la fenêtre : ses lectures et ses animations s'arrêtent, sa recherche et ses pages
/// restent. Le coffre verrouillé emporte ceux qui le montrent.
private struct ScreenKeeper<Screen: View>: UIViewControllerRepresentable {
    let destination: AppDestination
    let isLocked: Bool
    @ViewBuilder let screen: (AppDestination) -> Screen

    func makeUIViewController(context: Context) -> Container { Container() }

    func updateUIViewController(_ container: Container, context: Context) {
        container.show(destination, screen)
        if isLocked { container.forgetVault() }
    }

    final class Container: UIViewController {
        private var hosts: [AppDestination: UIHostingController<Screen>] = [:]
        private var shown: UIHostingController<Screen>?

        func show(_ destination: AppDestination, _ screen: (AppDestination) -> Screen) {
            // Ce que la coquille transmet a pu changer.
            for (kept, host) in hosts { host.rootView = screen(kept) }
            let host = hosts[destination] ?? UIHostingController(rootView: screen(destination))
            guard host !== shown else { return }
            hosts[destination] = host
            if let shown {
                shown.view.endEditing(true)
                shown.willMove(toParent: nil)
                shown.view.removeFromSuperview()
                shown.removeFromParent()
            }
            addChild(host)
            host.view.frame = view.bounds
            host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            host.view.backgroundColor = .clear
            view.addSubview(host.view)
            host.didMove(toParent: self)
            shown = host
        }

        /// Un écran caché ne se redessine pas : il garderait ce qu'il a lu.
        func forgetVault() {
            hosts = hosts.filter { $0.value === shown || $0.key.worksWhileLocked }
        }
    }
}

private struct ToggleSidebarKey: EnvironmentKey {
    static let defaultValue: (() -> Void)? = nil
}

extension EnvironmentValues {
    /// Montre ou cache la barre latérale. `nil` : il n'y en a pas.
    var toggleSidebar: (() -> Void)? {
        get { self[ToggleSidebarKey.self] }
        set { self[ToggleSidebarKey.self] = newValue }
    }
}

extension View {
    /// Le bouton de la barre latérale, sur le premier écran d'une pile. Rien sur iPhone.
    func sidebarButton() -> some View { modifier(SidebarButton()) }
}

private struct SidebarButton: ViewModifier {
    @Environment(\.toggleSidebar) private var toggle

    func body(content: Content) -> some View {
        // À côté de la barre latérale, un titre compact partout : elle dit déjà où l'on est.
        content.navigationBarTitleDisplayMode(toggle == nil ? .automatic : .inline).toolbar {
            if let toggle {
                ToolbarItem(placement: .topBarLeading) {
                    Button(action: toggle) { Image(systemName: "sidebar.leading") }
                        .accessibilityLabel("Barre latérale")
                }
            }
        }
    }
}
