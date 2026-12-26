import SwiftUI

/// Ce qu'ouvre une ligne de la liste des identités.
enum IdentityRoute: Hashable {
    case identity(UUID)
    case passkeys
    /// Les clés SSH et les certificats rangés comme entrées.
    case vaultKeys
}

/// Les identités de cet appareil : clés SSH, clés de signature, identité Brocolis, certificats, et les
/// passkeys en lecture. À placer dans une `NavigationStack`.
struct IdentitiesView: View {
    @State private var route: IdentityRoute?

    init(opening route: IdentityRoute? = nil) {
        _route = State(initialValue: route)
    }

    var body: some View {
        VaultColumns(
            route: $route, placeholder: "Choisissez une identité", symbol: "person.text.rectangle"
        ) {
            IdentityList(route: $route)
        } detail: { route in
            switch route {
            case .identity(let id):
                IdentityDetailView(id: id, follow: { self.route = .identity($0) }, close: { self.route = nil })
            case .passkeys:
                PasskeysView()
            case .vaultKeys:
                VaultKeysView()
            }
        }
        .navigationTitle("Identités")
    }
}

private struct IdentityList: View {
    private enum Sheet: Identifiable {
        case create, importSsh, importSigning, importCertificate, verify
        var id: Self { self }
    }

    @Binding var route: IdentityRoute?
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    /// `nil` : pas encore lues.
    @State private var groups: IdentityGroups?
    @State private var passkeys = 0
    @State private var vaultKeys = 0
    @State private var sheet: Sheet?
    /// L'identité neuve, à montrer une fois la feuille fermée.
    @State private var next: UUID?

    var body: some View {
        Group {
            if let groups {
                list(groups)
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task(id: vault.version) { await load() }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu { additions } label: { Image(systemName: "plus.circle.fill").font(.title3) }
                    .accessibilityLabel("Ajouter une identité")
            }
        }
        .sheet(item: $sheet, onDismiss: showNext) { sheet in
            switch sheet {
            case .create: CreateIdentityView { added($0, "Identité créée") }
            case .importSsh: ImportSshKeyView { added($0, "Clé SSH importée") }
            case .importSigning: ImportSigningKeyView { added($0, "Clé de signature importée") }
            case .importCertificate: ImportCertificateView { added($0, "Certificat importé") }
            case .verify: VerifySignatureView()
            }
        }
    }

    @ViewBuilder
    private var additions: some View {
        Button { sheet = .create } label: { Label("Créer une identité", systemImage: "sparkles") }
        Button { sheet = .importSsh } label: { Label("Importer une clé SSH", systemImage: "terminal") }
        Button { sheet = .importSigning } label: { Label("Importer une clé de signature", systemImage: "signature") }
        Button { sheet = .importCertificate } label: { Label("Importer un certificat", systemImage: "checkmark.seal") }
    }

    private func list(_ groups: IdentityGroups) -> some View {
        List {
            if groups.isEmpty {
                Section {
                    VStack(alignment: .leading, spacing: 12) {
                        Text("Aucune identité").font(.headline)
                        ForgeNote("Une identité est une paire de clés à votre nom\u{A0}: pour vous connecter à un serveur, signer un document, ou recevoir des secrets chiffrés. La clé privée reste dans le coffre de cet appareil.")
                        Button {
                            sheet = .create
                        } label: {
                            Label("Créer une identité", systemImage: "sparkles").frame(maxWidth: .infinity)
                        }
                        .buttonStyle(EmberButtonStyle())
                    }
                    .padding(.vertical, 8)
                }
                .listRowBackground(Color.surface.opacity(0.85))
            }
            ForEach(groups.current) { group in
                Section {
                    ForEach(group.identities) { row($0) }
                } header: {
                    Text(group.type.label).formNote()
                }
            }
            Section {
                RouteRow(to: IdentityRoute.passkeys, route: $route) {
                    ForgeRowLabel(
                        title: "Passkeys", detail: passkeys == 0 ? "Aucune pour l'instant" : counted(passkeys, "passkey", "passkeys"),
                        symbol: "person.badge.key.fill"
                    )
                }
                if vaultKeys > 0 {
                    RouteRow(to: IdentityRoute.vaultKeys, route: $route) {
                        ForgeRowLabel(
                            title: "Clés et certificats du coffre", detail: counted(vaultKeys, "entrée", "entrées"),
                            symbol: "key.horizontal.fill"
                        )
                    }
                }
                Button {
                    sheet = .verify
                } label: {
                    ForgeRowLabel(title: "Vérifier une signature", detail: "D'un texte ou d'un fichier reçu", symbol: "signature")
                }
                .buttonStyle(.plain)
                .listRowBackground(Color.surface.opacity(0.85))
            }
            if !groups.former.isEmpty {
                Section {
                    ForEach(groups.former) { row($0) }
                } header: {
                    Text("Remplacées et révoquées").formNote()
                } footer: {
                    Text("Une ancienne identité Brocolis lit encore les messages qui lui étaient destinés, sauf révoquée.").formNote()
                }
            }
        }
        .scrollContentBackground(.hidden)
    }

    private func row(_ identity: IdentitySummary) -> some View {
        let state = identity.state()
        return RouteRow(to: IdentityRoute.identity(identity.id), route: $route) {
            ForgeRowLabel(
                title: identity.name,
                detail: identity.isActive ? identity.algorithm.map(\.label) ?? identity.fingerprint : identity.kindLabel,
                symbol: identity.identityType.symbol,
                tint: state == .inService ? .ember : .textSecondary,
                mark: state == .inService ? nil : (state.symbol, state.color, state.label)
            )
        }
    }

    private func load() async {
        guard vault.isOpen else { return }
        let query = ItemQuery(filter: ItemFilter(state: .active, kinds: [.passkey]), sort: .title)
        do {
            let (identities, count, keys) = try await vault.read {
                (try $0.identities(), try $0.items(query: query).count, try $0.items(query: .vaultKeys).count)
            }
            guard !Task.isCancelled else { return }
            withAnimation(groups == nil ? nil : .snappy) { groups = IdentityGroups(identities) }
            (passkeys, vaultKeys) = (count, keys)
        } catch {
            if vault.isOpen, !Task.isCancelled { toasts.show(error) }
        }
    }

    private func added(_ id: UUID, _ message: String) {
        Haptics.success()
        toasts.show(message, symbol: "checkmark.seal.fill")
        next = id
    }

    private func showNext() {
        if let next { route = .identity(next) }
        next = nil
    }
}

extension IdentityState {
    var color: Color {
        switch self {
        case .inService: .success
        case .expired, .replaced: .warning
        case .revoked: .danger
        }
    }
}

// MARK: - Passkeys

/// Les passkeys du coffre, en lecture : iOS s'en sert, sur le site qui les a créées.
struct PasskeysView: View {
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var passkeys: [ItemSummary]?

    var body: some View {
        ForgePage {
            VStack(spacing: 10) {
                Image(systemName: "person.badge.key.fill")
                    .font(.largeTitle.weight(.semibold))
                    .foregroundStyle(Theme.ember)
                    .accessibilityHidden(true)
                Text("Passkeys")
                    .font(.title2.weight(.bold))
                    .accessibilityAddTraits(.isHeader)
                Text("Une passkey remplace le mot de passe d'un site. Elle ne se copie pas et ne sert que sur ce site\u{A0}: iOS la propose à la connexion.")
                    .font(.subheadline)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(Color.textSecondary)
            }
            if let passkeys, passkeys.isEmpty {
                ForgeSection(title: "Aucune passkey", symbol: "key.slash") {
                    ForgeNote("Quand un site propose d'en créer une, choisissez KeyForge. Il faut l'avoir activé dans Réglages → Général → Remplissage automatique et mots de passe.")
                }
            } else if let passkeys {
                ForEach(passkeys) { card($0) }
            } else {
                ProgressView()
            }
            ForgeSection(title: "Où elles sont", symbol: "icloud.fill") {
                ForEach((vault.status?.sync ?? SyncStatus()).passkeyNotes, id: \.self) { ForgeNote($0) }
            }
        }
        .task(id: vault.version) { await load() }
    }

    private func card(_ passkey: ItemSummary) -> some View {
        let home = vault.vaults.count > 1 ? vault.vaults.first { $0.id == passkey.vault }?.details.name : nil
        return ForgeSection(title: passkey.title, symbol: "person.badge.key.fill") {
            if let site = passkey.site { FactRow(title: "Site", value: site, symbol: "globe") }
            if !passkey.subtitle.isEmpty { FactRow(title: "Compte", value: passkey.subtitle, symbol: "person.fill") }
            FactRow(
                title: "Créée le", value: passkey.createdAt.formatted(date: .long, time: .omitted), symbol: "calendar"
            )
            if let home { FactRow(title: "Coffre", value: home, symbol: "lock.shield.fill") }
        }
    }

    private func load() async {
        guard vault.isOpen else { return }
        do {
            let found = try await vault.items(ItemQuery(filter: ItemFilter(state: .active, kinds: [.passkey]), sort: .title))
            if !Task.isCancelled { passkeys = found }
        } catch {
            if vault.isOpen, !Task.isCancelled { toasts.show(error) }
        }
    }
}

// MARK: - Clés et certificats du coffre

/// Les clés SSH et les certificats rangés comme entrées. Chacun ouvre sa fiche, celle du Coffre.
struct VaultKeysView: View {
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var keys: [ItemSummary]?
    @State private var shown: UUID?

    var body: some View {
        List {
            if let keys {
                Section {
                    ForEach(keys) { key in
                        RouteRow(to: key.id, route: $shown) { ItemRow(item: key, home: home(of: key)) }
                    }
                    if keys.isEmpty { ForgeNote("Il n'y en a plus dans le coffre.").listRowBackground(Color.surface.opacity(0.85)) }
                } header: {
                    Text("Clés et certificats du coffre").formNote()
                } footer: {
                    Text("Ce sont des entrées du coffre\u{A0}: elles se modifient depuis leur fiche, et suivent la synchronisation iCloud si elle est activée. Les identités, elles, restent sur cet appareil et se renouvellent ici.").formNote()
                }
            } else {
                ProgressView().frame(maxWidth: .infinity).listRowBackground(Color.clear)
            }
        }
        .scrollContentBackground(.hidden)
        .navigationDestination(item: $shown) { VaultDetailView(id: $0).id($0) }
        .task(id: vault.version) { await load() }
        // Verrouillé, le coffre referme ses fiches.
        .onChange(of: vault.showsContent) { _, isShown in
            if !isShown { shown = nil }
        }
    }

    private func home(of key: ItemSummary) -> String? {
        vault.vaults.count > 1 ? vault.vaults.first { $0.id == key.vault }?.details.name : nil
    }

    private func load() async {
        guard vault.isOpen else { return }
        do {
            let found = try await vault.items(.vaultKeys)
            if !Task.isCancelled { keys = found }
        } catch {
            if vault.isOpen, !Task.isCancelled { toasts.show(error) }
        }
    }
}
