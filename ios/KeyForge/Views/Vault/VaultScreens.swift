import SwiftUI

/// Le module Coffre : ses entrées, ses archives, sa corbeille, ses codes et ses coffres. Sa pile est dans
/// `AppNavigation` : l'accueil y mène aussi.
struct VaultView: View {
    @Environment(AppNavigation.self) private var navigation
    @Environment(VaultStore.self) private var vault

    var body: some View {
        @Bindable var navigation = navigation
        NavigationStack(path: $navigation.vaultPath) {
            VaultGate(opensAtOnce: true) {
                VaultHome(arriving: $navigation.arriving) { navigation.vaultPath.append($0) }
            }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(ForgeBackground(intensity: 0.6))
                .navigationTitle("Coffre")
                .sidebarButton()
                .vaultDestinations()
        }
        .onChange(of: vault.showsContent) { _, isShown in
            if !isShown { (navigation.vaultPath, navigation.arriving) = ([], nil) }
        }
    }
}

extension View {
    /// Les écrans du coffre, pour une pile de navigation qui y mène par `NavigationLink(value:)`.
    func vaultDestinations() -> some View {
        navigationDestination(for: VaultRoute.self) { route in
            switch route {
            case .item(let id):
                VaultDetailView(id: id)
            case .list(let state):
                ShelfView(state: state)
            case .codes:
                CodesView().background(ForgeBackground(intensity: 0.5)).navigationTitle("Codes")
            case .vaults:
                VaultsView()
            case .labels:
                EntryLabelsView()
            }
        }
    }
}

/// Une entrée neuve, dans l'éditeur de son type. Un document se choisit parmi les fichiers.
struct NewItemView: View {
    let kind: ItemKind
    var template: ItemTemplate?
    /// Le coffre d'arrivée. `nil` : le premier.
    var home: UUID?
    @Environment(ToastCenter.self) private var toasts
    @Environment(VaultStore.self) private var vault
    @Environment(AppNavigation.self) private var navigation

    var body: some View {
        if let draft = template.map({ ItemDraft(new: $0) }) ?? ItemDraft(new: kind) {
            ItemEditorView(new: draft, in: home) { ids in
                toasts.show(
                    ids.count > 1 ? "\(ids.count) entrées enregistrées" : "Entrée enregistrée", symbol: "lock.shield.fill"
                )
                show(ids)
            }
        } else {
            AddDocumentsView(home: home, onDone: show)
        }
    }

    private func show(_ ids: [UUID]) {
        if vault.isOpen { navigation.showAdded(ids) }
    }
}

/// Les types d'entrées à ajouter, puis les modèles de note, dans un menu.
struct NewItemButtons: View {
    let create: (ItemKind, ItemTemplate?) -> Void

    var body: some View {
        ForEach(ContentDraft.kinds + [.document], id: \.self) { button($0.label, $0.symbol, $0, nil) }
        Divider()
        ForEach(ItemTemplate.allCases, id: \.self) { button($0.label, $0.symbol, .secureNote, $0) }
    }

    private func button(_ title: String, _ symbol: String, _ kind: ItemKind, _ template: ItemTemplate?) -> some View {
        Button {
            Haptics.tap()
            create(kind, template)
        } label: {
            Label(title, systemImage: symbol)
        }
    }
}

private struct VaultHome: View {
    private struct NewItem: Identifiable {
        let id = UUID()
        let kind: ItemKind
        var template: ItemTemplate?
    }

    @Binding var arriving: UUID?
    let open: (VaultRoute) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(\.addsLow) private var addsLow
    @State private var new: NewItem?
    @State private var home: UUID?

    private var add: some View {
        Menu {
            NewItemButtons { new = NewItem(kind: $0, template: $1) }
        } label: {
            AddLabel()
        }
        .accessibilityLabel("Ajouter une entrée")
    }

    var body: some View {
        ItemBrowser(
            state: .active, home: $home, arriving: $arriving, open: { open(.item($0)) }, low: { if addsLow { add } }
        ) {
            Button { open(.codes) } label: { Label("Codes", systemImage: "clock.badge.checkmark") }
            Button { open(.list(.archived)) } label: { Label("Archives", systemImage: "archivebox") }
            Button { open(.list(.trashed)) } label: { Label("Corbeille", systemImage: "trash") }
            Button { open(.labels) } label: { Label("Dossiers et étiquettes", systemImage: "folder") }
            Button { open(.vaults) } label: { Label("Gérer les coffres", systemImage: "lock.shield") }
        } trailing: {
            if !addsLow { add }
        } empty: {
            EmptyVaultView {
                Haptics.tap()
                new = NewItem(kind: .login)
            }
        }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) { LockButton() }
        }
        .sheet(item: $new) { NewItemView(kind: $0.kind, template: $0.template, home: home) }
    }
}

/// Les archives, ou la corbeille.
struct ShelfView: View {
    let state: ItemState
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var isConfirming = false
    /// Le coffre que la liste montre ; vider la corbeille ne vide que la sienne.
    @State private var home: UUID?

    private var isTrash: Bool { state == .trashed }

    private var count: Int {
        vault.vaults.filter { home == nil || $0.id == home }.reduce(0) { $0 + $1.trashed }
    }

    var body: some View {
        ItemBrowser(state: state, home: $home, low: {}) {} trailing: {
            if isTrash, count > 0 {
                Button("Vider", role: .destructive) { isConfirming = true }
            }
        } empty: {
            ContentUnavailableView {
                Label(isTrash ? "La corbeille est vide" : "Aucune archive", systemImage: isTrash ? "trash" : "archivebox")
            } description: {
                Text(isTrash
                    ? "Une entrée supprimée y reste trente jours, puis s'efface."
                    : "Une entrée archivée est gardée, sans être proposée au remplissage automatique.").formNote()
            }
        }
        .background(ForgeBackground(intensity: 0.5))
        .navigationTitle(isTrash ? "Corbeille" : "Archives")
        .confirmationDialog(title, isPresented: $isConfirming, titleVisibility: .visible) {
            Button("Effacer définitivement", role: .destructive) { empty() }
        } message: {
            Text("\(counted(count, "entrée sera effacée avec son", "entrées seront effacées avec leur")) historique, sans retour possible.")
        }
    }

    private var title: String {
        guard let home, vault.vaults.count > 1, let name = vault.vaults.first(where: { $0.id == home })?.details.name else {
            return "Vider la corbeille\u{202F}?"
        }
        return "Vider la corbeille du coffre «\u{A0}\(name)\u{A0}»\u{202F}?"
    }

    private func empty() {
        let home = home
        Task {
            guard await vault.authorize(.delete, reason: "Videz la corbeille") else { return }
            ItemActions(vault, toasts).run("Corbeille vidée", symbol: "trash.fill") {
                try await vault.emptyTrash(of: home)
                Haptics.warning()
            }
        }
    }
}

struct EmptyVaultView: View {
    let add: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(spacing: 22) {
            Spacer()
            Image(systemName: "key.viewfinder")
                .font(.system(size: 72, weight: .semibold))
                .foregroundStyle(Theme.ember)
                .symbolEffect(.pulse, options: .repeating, isActive: !reduceMotion)
                .keyframeAnimator(initialValue: 0.0, repeating: !reduceMotion) { view, offset in
                    view.offset(y: offset)
                } keyframes: { _ in
                    KeyframeTrack {
                        CubicKeyframe(-10, duration: 1.2)
                        CubicKeyframe(0, duration: 1.2)
                    }
                }
                .accessibilityHidden(true)
            Text("Votre coffre est vide")
                .font(.title2.weight(.bold))
                .accessibilityAddTraits(.isHeader)
            Text("Mots de passe, cartes, notes, clés, documents\u{A0}: ce que vous y rangez reste chiffré sur cet appareil.")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 36)
            Button(action: add) {
                Label("Ajouter un identifiant", systemImage: "plus")
            }
            .buttonStyle(EmberButtonStyle(compact: true))
            Spacer()
        }
        .frame(maxWidth: .infinity)
        .scrollsWhenTooTall()
    }
}
