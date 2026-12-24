import SwiftUI

/// Ouvre les messages `[[BROCOLIS:v4:…]]` chiffrés pour cet appareil. Le message à ouvrir, puis ceux qui attendent d'être rangés. Un message ouvert est déjà dans le coffre
/// (`Inbox`) : fermer l'app ou la verrouiller ne le perd pas.
struct ReceivePane: View {
    @Environment(VaultStore.self) private var vault
    @State private var token = ""
    @State private var waiting: [ItemSummary]?
    /// Ceux dont le contenu est montré : les nouveaux, puis ceux que l'on déplie.
    @State private var unfolded: Set<UUID> = []
    @State private var loose: [Reception.Loose] = []
    @State private var refused: [String] = []
    @State private var problem: String?

    var body: some View {
        ForgePage {
            PQBadge().entrance()
            form.entrance(delay: 0.06)
            ForEach(Array(refused.enumerated()), id: \.offset) { _, message in
                ErrorLine(message: message).forgeCard()
            }
            ForEach(loose) { message in
                LooseCard(message: message, retry: takeWaiting)
            }
            if let problem { ErrorLine(message: problem).forgeCard() }
            if let waiting, !waiting.isEmpty {
                SectionTitle(title: "À ranger", symbol: "tray.full.fill")
                ForEach(waiting) { summary in
                    if unfolded.contains(summary.id) {
                        ReceivedCard(id: summary.id)
                    } else {
                        folded(summary)
                    }
                }
                ForgeNote("Ces messages sont déjà dans votre coffre, parmi les archives\u{A0}: ils y restent si vous quittez cet écran.")
            }
        }
        .animation(.spring(response: 0.5, dampingFraction: 0.82), value: waiting)
        .task(id: vault.version) { await load() }
        .task { await takeWaiting() }
    }

    private var form: some View {
        ForgeSection(title: "Le message chiffré", symbol: "envelope.badge.shield.half.filled") {
            TokenEditor(text: $token, placeholder: "[[BROCOLIS:v4:…]]")
            WorkButton(title: "Coller", symbol: "doc.on.clipboard", isQuiet: true) { token = try Picked.pasted() }
            WorkButton(title: "Ouvrir avec mon identité", symbol: "lock.open.fill", isEnabled: !token.isEmpty) { try await open() }
            ForgeNote("Un message ne s'ouvre qu'une fois\u{A0}: KeyForge met aussitôt son contenu à l'abri dans le coffre. Vous choisissez ensuite de le ranger ou de le supprimer.")
        }
    }

    private func folded(_ summary: ItemSummary) -> some View {
        Button {
            withAnimation(.snappy) { _ = unfolded.insert(summary.id) }
        } label: {
            HStack(spacing: 12) {
                ForgeRowLabel(
                    title: summary.title, detail: "Reçu le \(summary.createdAt.formatted(date: .long, time: .shortened))",
                    symbol: summary.kind.symbol
                )
                Spacer(minLength: 0)
                Image(systemName: "chevron.down").foregroundStyle(Color.textSecondary).accessibilityHidden(true)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityHint("Montre le message")
        .forgeCard()
    }

    private func open() async throws {
        let text = token
        (refused, problem) = ([], nil)
        let reception = try await vault.change(.entries) { try $0.openMessages(text) }
        unfolded.formUnion(reception.kept)
        loose += reception.loose
        token = ""
        withAnimation(.spring) { refused = reception.refused }
        if reception.kept.isEmpty, reception.loose.isEmpty { Haptics.warning() } else { Haptics.success() }
        await load()
    }

    /// Les messages que le coffre n'a pas encore pris : l'app a été fermée trop tôt, ou la place manquait.
    private func takeWaiting() async {
        guard vault.isOpen, let waits = try? await vault.read({ try !$0.waitingMessages().isEmpty }) else { return }
        // Sans rien à ranger, le coffre n'a pas à changer.
        guard waits else { return loose = [] }
        do {
            let reception = try await vault.change(.entries) { try $0.takeWaitingMessages() }
            unfolded.formUnion(reception.kept)
            loose = reception.loose
            if !reception.kept.isEmpty { Haptics.success() }
        } catch {
            if vault.isOpen { problem = error.localizedDescription }
        }
    }

    private func load() async {
        guard vault.isOpen else { return }
        do {
            let found = try await vault.read { try $0.inbox() }
            if !Task.isCancelled { waiting = found }
        } catch {
            if vault.isOpen, !Task.isCancelled { problem = error.localizedDescription }
        }
    }
}

// MARK: - Un message

/// Un message reçu : son expéditeur, son contenu, et de quoi le ranger.
private struct ReceivedCard: View {
    private struct Content: Equatable, Sendable {
        var item: Item
        var origin: InboxOrigin?
        var sender: InboxSender?
    }

    private enum Sheet: Identifiable {
        case keep, addSender(String), compare(ContactSummary)

        var id: String {
            switch self {
            case .keep: "ranger"
            case .addSender(let key): key
            case .compare(let contact): contact.id.uuidString
            }
        }
    }

    let id: UUID
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var content: Content?
    @State private var sheet: Sheet?
    @State private var isPicking = false
    @State private var isKeeping = false
    /// Le coffre d'arrivée d'un fichier.
    @State private var home: UUID?
    @State private var problem: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let content {
                card(content)
            } else if problem == nil {
                ProgressView().frame(maxWidth: .infinity)
            }
            if let problem { ErrorLine(message: problem) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .transition(.scale(scale: 0.92).combined(with: .opacity))
        .task(id: vault.version) { await load() }
    }

    @ViewBuilder
    private func card(_ content: Content) -> some View {
        let item = content.item
        Label(item.title, systemImage: content.origin?.file == nil ? item.payload.kind.symbol : "doc.fill")
            .font(.headline)
            .accessibilityAddTraits(.isHeader)
        if let sender = content.sender {
            from(sender, content.origin)
        } else {
            // Une entrée trop pleine pour que KeyForge y note son expéditeur : le dire, plutôt que de se taire.
            RemarkLine.warning("KeyForge n'a pas pu noter qui a envoyé cette entrée. Ne vous fiez pas à son titre\u{A0}: traitez-la comme venant d'un inconnu.")
        }
        if let file = content.origin?.file {
            fileActions(file)
        } else {
            ReceivedFields(item: item)
            Button { sheet = .keep } label: {
                Label("Ranger dans le coffre", systemImage: "tray.and.arrow.down.fill").frame(maxWidth: .infinity)
            }
            .buttonStyle(EmberButtonStyle())
        }
        Button(role: .destructive) { discard() } label: {
            Label("Supprimer", systemImage: "trash").wideLabel()
        }
        .buttonStyle(.bordered)
        .tint(.danger)
        .sheet(item: $sheet) { sheet in
            switch sheet {
            case .keep: KeepReceivedView(item: item, isText: content.origin?.isText == true)
            case .addSender(let key): AddContactView(expected: key) { _ in }
            case .compare(let contact): CompareFingerprintView(contact: contact)
            }
        }
    }

    @ViewBuilder
    private func from(_ sender: InboxSender, _ origin: InboxOrigin?) -> some View {
        RemarkLine(
            sender.label, symbol: sender.isTrusted ? "checkmark.seal.fill" : "exclamationmark.shield.fill",
            color: sender.isTrusted ? .success : .warning
        )
        if !sender.isTrusted, let origin {
            FactRow(title: "Clé d'échange", value: origin.sender, symbol: "key.horizontal.fill", isCode: true)
            switch sender {
            case .unknown:
                RemarkLine.warning("N'importe qui a pu écrire ce message. Avant de vous y fier, demandez son paquet de clés à celui que vous croyez reconnaître\u{A0}: KeyForge dira si c'est bien sa clé.")
                Button { sheet = .addSender(origin.sender) } label: {
                    Label("Ajouter l'expéditeur aux contacts", systemImage: "person.badge.plus").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
            case .unverified(let contact):
                RemarkLine.warning("Comparez l'empreinte de \(contact.name) avant de faire confiance au message.")
                Button { sheet = .compare(contact) } label: {
                    Label("Comparer l'empreinte", systemImage: "person.2.fill").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
            default:
                EmptyView()
            }
        }
    }

    @ViewBuilder
    private func fileActions(_ file: InboxOrigin.File) -> some View {
        FactRow(title: "Taille", value: Int64(clamping: file.size).formatted(.byteCount(style: .file)), symbol: "internaldrive.fill")
        ForgeNote("Le fichier chiffré accompagne le message, sous le nom \(file.blobName). Enregistrez-le dans Fichiers, puis choisissez-le ici.")
        VaultPicker(isInCard: true, selection: $home)
        Button { isPicking = true } label: {
            if isKeeping {
                ProgressView().frame(maxWidth: .infinity).accessibilityLabel("Déchiffrement en cours")
            } else {
                Label("Choisir le fichier et le ranger", systemImage: "tray.and.arrow.down.fill").frame(maxWidth: .infinity)
            }
        }
        .buttonStyle(EmberButtonStyle())
        .disabled(isKeeping)
        .fileImporter(isPresented: $isPicking, allowedContentTypes: [.item]) { result in
            switch result {
            case .success(let url): keep(url)
            case .failure(let error): problem = error.localizedDescription
            }
        }
    }

    private func load() async {
        guard vault.isOpen else { return }
        let id = id
        do {
            let found = try await vault.read { session in
                let item = try session.item(id: id), origin = item.origin
                return Content(item: item, origin: origin, sender: try origin.map { try session.sender(of: $0) })
            }
            if !Task.isCancelled { (content, problem) = (found, nil) }
        } catch let error as KeyForgeError where error.code == .notFound {
            // Rangé ou supprimé : la liste va l'enlever.
        } catch {
            if vault.isOpen, !Task.isCancelled { problem = error.localizedDescription }
        }
    }

    private func keep(_ url: URL) {
        let id = id
        // Celui que montre le menu, s'il existe encore.
        let chosen = vault.vaults.first { $0.id == home }, target = chosen?.id
        problem = nil
        isKeeping = true
        Task {
            defer { isKeeping = false }
            do {
                let picked = PickedFile(url: url)
                try await Task.detached { try picked.download() }.value
                try await vault.keepingOpen {
                    try await vault.change { session in
                        _ = try picked.access { try session.keepFile(id, blob: $0, vault: target ?? session.firstVault()) }
                    }
                }
                Haptics.success()
                let place = vault.vaults.count > 1 ? chosen.map { "«\u{A0}\($0.details.name)\u{A0}»" } : nil
                toasts.show("Document rangé dans \(place ?? "le coffre")", symbol: "tray.and.arrow.down.fill")
            } catch {
                Haptics.warning()
                withAnimation(.snappy) { problem = error.localizedDescription }
            }
        }
    }

    private func discard() {
        let id = id
        Task {
            do {
                try await vault.trash([id])
                Haptics.warning()
                toasts.show("À la corbeille pour trente jours", symbol: "trash")
            } catch {
                toasts.show(error)
            }
        }
    }
}

/// Le contenu d'une entrée reçue, secrets masqués.
private struct ReceivedFields: View {
    let item: Item

    var body: some View {
        let fields = item.displayFields()
        ForEach(fields) { field in
            // Un code se calcule une fois l'entrée rangée : un compteur ne doit pas avancer pour rien.
            if field.kind == .code {
                ForgeNote("Elle porte aussi un code de validation, que KeyForge montrera une fois rangée.")
            } else {
                SecretField(item: item.id, field: field)
            }
        }
    }
}

/// Un message ouvert que le coffre a refusé : le cœur le garde à part.
private struct LooseCard: View {
    let message: Reception.Loose
    /// Essaie de nouveau de ranger tout ce qui attend.
    let retry: @MainActor () async -> Void

    var body: some View {
        ForgeSection(title: message.item.title, symbol: "exclamationmark.triangle.fill") {
            ErrorLine(message: message.problem)
            RemarkLine.warning("Ce message n'a pas pu entrer dans le coffre. KeyForge le garde à part trente jours et réessaiera chaque fois que vous ouvrirez cet écran\u{202F}; passé ce délai, il s'efface.")
            ReceivedFields(item: message.item)
            WorkButton(title: "Réessayer", symbol: "arrow.clockwise") {
                await retry()
            }
        }
    }
}

/// Où, et comment, ranger un message reçu.
private struct KeepReceivedView: View {
    let item: Item
    let isText: Bool
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var title = ""
    @State private var asPassword = true
    @State private var home: UUID?

    var body: some View {
        ForgeSheet(title: "Ranger") {
            ForgeSection(title: "Dans le coffre", symbol: "tray.and.arrow.down.fill") {
                WellField(title: "Titre", text: $title)
                if isText {
                    KindPicker(title: "Ce texte est", choices: [(true, "Un mot de passe"), (false, "Une note")], selection: $asPassword)
                }
                if vault.vaults.count > 1 {
                    CardPicker(title: "Coffre", selection: $home) {
                        ForEach(vault.vaults) { Text($0.details.name).tag(Optional($0.id)) }
                    }
                }
                if case .login(let login) = item.payload, !login.urls.isEmpty {
                    ForgeNote("Rangé, il sera proposé par le remplissage automatique sur \(login.urls.joined(separator: ", ")).")
                }
                WorkButton(title: "Ranger", symbol: "tray.and.arrow.down.fill") {
                    let id = item.id, title = title, home = home ?? item.vault, asPassword = isText && asPassword
                    try await vault.change { try $0.keep(id, title: title, vault: home, asPassword: asPassword) }
                    Haptics.success()
                    toasts.show("Rangé dans le coffre", symbol: "tray.and.arrow.down.fill")
                    dismiss()
                }
            }
        }
        .onAppear {
            (title, home) = (item.title, item.vault)
            // Un long texte n'est pas un mot de passe.
            if case .secureNote(let note) = item.payload {
                asPassword = note.content.value.count <= 128 && !note.content.value.contains(where: \.isNewline)
            }
        }
    }
}
