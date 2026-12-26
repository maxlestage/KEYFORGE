import SwiftUI

/// Tous les codes de validation du coffre, en direct : identifiants et entrées qui n'ont qu'un code.
/// À poser dans une pile de navigation qui a les écrans du coffre (`vaultDestinations`).
struct CodesView: View {
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.addsLow) private var addsLow
    @State private var search = ""
    @State private var isSearching = false
    /// `nil` : pas encore lus.
    @State private var items: [ItemSummary]?
    @State private var creating: NewCode?
    /// Quand les codes ont été montrés, si la politique veut une authentification d'abord.
    @State private var revealedAt: Date?

    private struct NewCode: Identifiable {
        let id = UUID()
        var draft: ItemDraft
    }

    private struct Request: Equatable {
        var text: String
        var revision: Int
        var isOpen: Bool
    }

    private var isGuarded: Bool { settings.policy.authToReveal && revealedAt == nil }

    var body: some View {
        Group {
            if let items, items.isEmpty, search.isEmpty {
                empty
            } else if let items {
                list(items)
            } else {
                ProgressView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .safeAreaInset(edge: .bottom) {
            // Sans aucun code, l'écran a déjà son bouton au milieu.
            if addsLow, !isSearching, items?.isEmpty == false { add.lowAction() }
        }
        .toolbar {
            if !addsLow { ToolbarItem(placement: .topBarTrailing) { add } }
        }
        .task(id: Request(text: search, revision: vault.revision, isOpen: vault.isOpen)) { await load() }
        .task(id: revealedAt) {
            guard revealedAt != nil else { return }
            try? await Task.sleep(for: .seconds(settings.policy.revealTimeout))
            if !Task.isCancelled { revealedAt = nil }
        }
        .sheet(item: $creating) { new in
            ItemEditorView(new: new.draft) { ids in
                toasts.show(ids.count > 1 ? "\(ids.count) codes enregistrés" : "Code enregistré", symbol: "clock.badge.checkmark.fill")
            }
        }
    }

    private var add: some View {
        Button(action: create) { AddLabel() }.accessibilityLabel("Ajouter un code de validation")
    }

    private func create() {
        Haptics.tap()
        creating = ItemDraft(new: .otp).map { NewCode(draft: $0) }
    }

    private func load() async {
        guard vault.isOpen else { return }
        var listing = ItemListing()
        listing.codes = true
        do {
            let found = try await vault.items(listing.query(search))
            if !Task.isCancelled { items = found }
        } catch {
            if vault.isOpen, !Task.isCancelled { toasts.show(error) }
        }
    }

    private var empty: some View {
        ContentUnavailableView {
            Label("Aucun code de validation", systemImage: "clock.badge.checkmark")
        } description: {
            Text("Sur un site, activez la validation en deux étapes et choisissez «\u{A0}application d'authentification\u{A0}»\u{A0}: KeyForge scanne son QR code, puis calcule les codes ici, sans réseau.").formNote()
        } actions: {
            Button(action: create) { Label("Ajouter un code", systemImage: "qrcode.viewfinder") }
                .buttonStyle(EmberButtonStyle(compact: true))
        }
    }

    private func list(_ items: [ItemSummary]) -> some View {
        List {
            if isGuarded, !items.isEmpty {
                Section {
                    Button(action: reveal) { Label("Afficher les codes", systemImage: "eye") }
                } footer: {
                    Text("Votre politique de confidentialité demande une authentification avant de montrer un secret.").formNote()
                }
                .listRowBackground(Color.surface.opacity(0.85))
            }
            Section {
                ForEach(items) { row($0) }
            } header: {
                Text(counted(items.count, "code", "codes")).formNote()
            }
            if items.isEmpty {
                ContentUnavailableView {
                    Label("Aucun résultat", systemImage: "magnifyingglass")
                } description: {
                    Text("Aucun code ne correspond à «\u{A0}\(search)\u{A0}».").formNote()
                }
                .listRowBackground(Color.clear)
            }
        }
        .scrollContentBackground(.hidden)
        .searchable(text: $search, isPresented: $isSearching, prompt: "Titre, site, compte…")
    }

    private func row(_ item: ItemSummary) -> some View {
        NavigationLink(value: VaultRoute.item(item.id)) {
            AdaptiveRow(spacing: 14) {
                ItemBadge(kind: item.kind, title: item.title, side: 42)
                VStack(alignment: .leading, spacing: 2) {
                    Text(item.title.isEmpty ? "Sans titre" : item.title)
                        .font(.body.weight(.semibold))
                    if !item.subtitle.isEmpty {
                        Text(item.subtitle).font(.footnote).foregroundStyle(Color.textSecondary)
                    }
                    OneTimeCodeCard(source: .item(item.id), isCompact: true, isRevealed: revealedAt != nil)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.vertical, 4)
        }
        .listRowBackground(Color.surface.opacity(0.85))
    }

    private func reveal() {
        Task {
            if await vault.authorize(.reveal, reason: "Affichez vos codes de validation") { revealedAt = Date() }
        }
    }
}
