import SwiftUI

/// Les outils, sur iPhone. Sur iPad, la barre latérale les montre dépliés.
struct ToolsView: View {
    @Environment(AppNavigation.self) private var navigation

    var body: some View {
        @Bindable var navigation = navigation
        NavigationStack {
            ToolScroll {
                CardGrid {
                    ForEach(AppTool.allCases) { tool in
                        Button {
                            navigation.tool = tool
                        } label: {
                            ToolCard(title: tool.title, detail: tool.detail, symbol: tool.symbol)
                        }
                        .buttonStyle(PressableStyle())
                    }
                }
            }
            .background(ForgeBackground(intensity: 0.6))
            .navigationTitle("Outils")
            // Un autre écran peut ouvrir un outil : la page demandée remplace celle qui était là.
            .navigationDestination(item: $navigation.tool) { ToolScreen(tool: $0).id($0) }
        }
    }
}

/// L'écran d'un outil, à montrer dans une pile de navigation. Il ouvre lui-même le coffre.
struct ToolScreen: View {
    let tool: AppTool

    var body: some View {
        switch tool {
        case .identities: IdentitiesView()
        case .sharing: SharingView()
        case .developer: DeveloperView()
        case .recovery: RecoveryView()
        case .journal: JournalTool()
        }
    }
}

/// Le journal hors d'un `ControlStack` : une ligne ouvre l'élément qu'elle cite.
private struct JournalTool: View {
    @Environment(AppNavigation.self) private var navigation
    @Environment(VaultStore.self) private var vault
    @State private var page: ControlRoute?

    var body: some View {
        JournalView(open: open)
            .navigationDestination(item: $page) { ControlScreen(route: $0, open: open).id($0) }
            // Verrouillé, le coffre referme ses fiches.
            .onChange(of: vault.showsContent) { _, isShown in
                if !isShown { page = nil }
            }
    }

    private func open(_ route: ControlRoute) {
        if route.isPage { page = route } else { navigation.open(route) }
    }
}
