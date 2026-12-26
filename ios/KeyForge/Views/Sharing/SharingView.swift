import SwiftUI

/// Ce qu'ouvre une ligne de l'écran de partage.
enum SharingRoute: Hashable {
    case contact(UUID)
    case receive
    case mine
    case sessions
}

/// Le partage : envoyer, recevoir, ses contacts et ses conversations. À placer dans une `NavigationStack`.
struct SharingView: View {
    @State private var route: SharingRoute?

    init(opening route: SharingRoute? = nil) {
        _route = State(initialValue: route)
    }

    var body: some View {
        VaultColumns(route: $route, placeholder: "Choisissez un contact", symbol: "person.2.fill") {
            SharingList(route: $route)
        } detail: { route in
            switch route {
            case .contact(let id): ContactDetailView(id: id, close: { self.route = nil })
            case .receive: ReceivePane()
            case .mine: CurrentIdentityPane(close: { self.route = nil })
            case .sessions: SessionsView()
            }
        }
        .navigationTitle("Partage")
    }
}

private struct SharingList: View {
    private struct Content: Equatable, Sendable {
        var contacts: [ContactSummary]
        var sessions: Int
        /// Les messages reçus qui attendent d'être rangés.
        var waiting: Int
        var fingerprint: String?
    }

    private enum Sheet: Identifiable {
        case send, addContact
        var id: Self { self }
    }

    @Binding var route: SharingRoute?
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var content: Content?
    @State private var sheet: Sheet?
    /// Le contact neuf, à montrer une fois la feuille fermée.
    @State private var next: UUID?

    var body: some View {
        Group {
            if let content {
                list(content)
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task(id: vault.version) { await load() }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    sheet = .addContact
                } label: {
                    Image(systemName: "person.crop.circle.badge.plus").font(.title3)
                }
                .accessibilityLabel("Ajouter un contact")
            }
        }
        .sheet(item: $sheet, onDismiss: {
            if let next { route = .contact(next) }
            next = nil
        }) { sheet in
            switch sheet {
            case .send: SendEncryptedView()
            case .addContact: AddContactView { next = $0 }
            }
        }
    }

    private func list(_ content: Content) -> some View {
        List {
            Section {
                Button {
                    sheet = .send
                } label: {
                    // Pas un `Label` : dans une liste, l'icône y réserve une colonne qui, en très grand
                    // texte, ne laisse plus la place des mots.
                    HStack(spacing: 10) {
                        Image(systemName: "paperplane.fill").accessibilityHidden(true)
                        Text("Envoyer un secret").fixedSize(horizontal: false, vertical: true)
                    }
                    .frame(maxWidth: .infinity)
                }
                // La ligne couperait net le halo.
                .buttonStyle(EmberButtonStyle(glows: false))
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 8, trailing: 0))
                .listRowSeparator(.hidden)
            }
            Section {
                RouteRow(to: SharingRoute.receive, route: $route) {
                    ForgeRowLabel(
                        title: "Recevoir",
                        detail: content.waiting == 0
                            ? "Ouvrir un message chiffré pour vous"
                            : counted(content.waiting, "message à ranger", "messages à ranger"),
                        symbol: "envelope.open.fill",
                        mark: content.waiting == 0 ? nil : ("tray.full.fill", .gold, "À ranger")
                    )
                }
                RouteRow(to: SharingRoute.mine, route: $route) {
                    ForgeRowLabel(
                        title: "Mon paquet de clés", detail: content.fingerprint ?? "À donner à qui veut vous écrire", symbol: "qrcode"
                    )
                }
            }
            Section {
                ForEach(content.contacts) { contact in
                    RouteRow(to: SharingRoute.contact(contact.id), route: $route) {
                        ForgeRowLabel(
                            title: contact.name, detail: contact.status.label, symbol: "person.fill",
                            tint: contact.status == .revoked ? .textSecondary : .ember,
                            mark: (contact.status.symbol, contact.status.color, contact.status.label)
                        )
                    }
                }
                if content.contacts.isEmpty {
                    VStack(alignment: .leading, spacing: 12) {
                        ForgeNote("Aucun contact. Demandez à quelqu'un son paquet de clés\u{A0}: KeyForge pourra lui envoyer des secrets que lui seul ouvrira.")
                        Button {
                            sheet = .addContact
                        } label: {
                            Label("Ajouter un contact", systemImage: "person.badge.plus").wideLabel()
                        }
                        .buttonStyle(.bordered)
                        .tint(.ember)
                    }
                    .padding(.vertical, 6)
                    .listRowBackground(Color.surface.opacity(0.85))
                }
            } header: {
                Text("Contacts").formNote()
            }
            if content.sessions > 0 {
                Section {
                    RouteRow(to: SharingRoute.sessions, route: $route) {
                        ForgeRowLabel(
                            title: "Conversations", detail: counted(content.sessions, "en cours", "en cours"),
                            symbol: "bubble.left.and.bubble.right.fill"
                        )
                    }
                }
            }
        }
        .scrollContentBackground(.hidden)
    }

    private func load() async {
        guard vault.isOpen else { return }
        do {
            let found = try await vault.read { session in
                Content(
                    contacts: try session.contacts(), sessions: try session.shareSessions().count,
                    waiting: try session.messagesToFile(), fingerprint: try session.currentIdentity()?.fingerprint
                )
            }
            guard !Task.isCancelled else { return }
            withAnimation(content == nil ? nil : .snappy) { content = found }
        } catch {
            if vault.isOpen, !Task.isCancelled { toasts.show(error) }
        }
    }
}

extension ContactStatus {
    var color: Color {
        switch self {
        case .unverified: .warning
        case .verified: .success
        case .revoked: .danger
        }
    }
}

// MARK: - Mon paquet

/// L'identité Brocolis de cet appareil, créée à la première visite : son paquet de clés à partager.
struct CurrentIdentityPane: View {
    let close: () -> Void
    @Environment(VaultStore.self) private var vault
    @State private var id: UUID?
    @State private var problem: String?

    var body: some View {
        Group {
            if let id {
                IdentityDetailView(id: id, follow: { self.id = $0 }, close: close).id(id)
            } else if let problem {
                ErrorLine(message: problem).padding(20).forgeColumn()
            } else {
                ProgressView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task(id: vault.isOpen) {
            guard vault.isOpen, id == nil else { return }
            do {
                let current = try await vault.read { try $0.currentIdentity() }
                if let current { return id = current.id }
                id = try await vault.change(.none) { try $0.ensureIdentity().id }
            } catch {
                if vault.isOpen { problem = error.localizedDescription }
            }
        }
    }
}

// MARK: - Conversations

/// Les conversations chiffrées en cours, et de quoi y mettre fin.
struct SessionsView: View {
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var sessions: [ShareSessionSummary]?
    @State private var names: [UUID: String] = [:]
    @State private var devices: [UUID: String] = [:]

    var body: some View {
        ForgePage {
            VStack(spacing: 10) {
                Image(systemName: "bubble.left.and.bubble.right.fill")
                    .font(.largeTitle.weight(.semibold))
                    .foregroundStyle(Theme.ember)
                    .accessibilityHidden(true)
                Text("Conversations")
                    .font(.title2.weight(.bold))
                    .accessibilityAddTraits(.isHeader)
                Text("Dans une conversation, chaque message a sa propre clé, effacée après usage. KeyForge oublie d'elle-même celles qui ne servent plus.")
                    .font(.subheadline)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(Color.textSecondary)
            }
            if let sessions, sessions.isEmpty {
                ForgeNote("Aucune conversation en cours.").multilineTextAlignment(.center)
            } else if let sessions {
                VStack(alignment: .leading, spacing: 14) {
                    ForEach(sessions) { session in
                        SessionRow(
                            session: session, name: session.contact.flatMap { names[$0] } ?? "Expéditeur inconnu",
                            device: devices[session.identity]
                        )
                    }
                }
                .forgeCard()
                ForgeNote("Terminez une conversation si votre correspondant a changé d'appareil, ou s'il ne lit plus vos messages\u{A0}: la prochaine repartira à neuf.")
            } else {
                ProgressView()
            }
        }
        .task(id: vault.version) { await load() }
    }

    private func load() async {
        guard vault.isOpen else { return }
        do {
            let (found, contacts, devices) = try await vault.read { (try $0.shareSessions(), try $0.contacts(), try $0.deviceNames()) }
            guard !Task.isCancelled else { return }
            self.devices = devices
            names = Dictionary(uniqueKeysWithValues: contacts.map { ($0.id, $0.name) })
            withAnimation(sessions == nil ? nil : .snappy) { sessions = found }
        } catch {
            if vault.isOpen, !Task.isCancelled { toasts.show(error) }
        }
    }
}

/// Une conversation, et sa fin.
struct SessionRow: View {
    let session: ShareSessionSummary
    let name: String
    /// L'identité de ce côté, quand il y en a plusieurs.
    var device: String?
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var isConfirming = false

    var body: some View {
        AdaptiveRow {
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.subheadline.weight(.semibold))
                Group {
                    Text("Dernier message le \(session.lastUsedAt.formatted(date: .long, time: .shortened))")
                    if let device { Text("Avec votre identité «\u{A0}\(device)\u{A0}»") }
                }
                .font(.footnote)
                .foregroundStyle(Color.textSecondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            Button(role: .destructive) { isConfirming = true } label: { Text("Terminer").barLabel() }
                .buttonStyle(.bordered)
                .tint(.danger)
                .accessibilityLabel("Terminer la conversation avec \(name)")
        }
        .confirmationDialog(
            "Terminer la conversation avec \(name)\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible
        ) {
            Button("Terminer et effacer ses clés", role: .destructive) { end() }
        } message: {
            Text("Ses messages encore en route deviendront illisibles.")
        }
    }

    private func end() {
        let id = session.id
        Task {
            guard await vault.authorize(.delete, reason: "Terminez cette conversation") else { return }
            do {
                try await vault.change(.none) { try $0.endShareSession(id: id) }
                Haptics.warning()
                toasts.show("Conversation terminée", symbol: "bubble.left.and.bubble.right.fill")
            } catch {
                toasts.show(error)
            }
        }
    }
}
