import SwiftUI

/// La fiche d'une entrée, quel que soit son type. Ses secrets sont lus à l'ouverture et oubliés avec
/// l'écran.
struct VaultDetailView: View {
    let id: UUID
    /// À côté de la liste : de quoi vider la colonne. `nil` : la fiche est dans une pile de navigation.
    var close: (() -> Void)?
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(AppNavigation.self) private var navigation
    @Environment(\.dismiss) private var dismiss
    @State private var item: Item?
    /// L'identité à laquelle l'entrée renvoie.
    @State private var identity: IdentitySummary?
    /// Le nom du projet d'une clé d'API.
    @State private var project: String?
    @State private var isMissing = false
    @State private var problem: String?
    @State private var sheet: DetailSheet?
    @State private var purging: [UUID]?

    init(id: UUID, close: (() -> Void)? = nil) {
        self.id = id
        self.close = close
    }

    private enum DetailSheet: Identifiable {
        case editor(Item)
        case history
        case sending(SecretToSend)
        /// L'entrée entière, ou le fichier d'un document.
        case sendingAll(ItemSummary)
        /// Un secret de développeur : une nouvelle valeur.
        case renewing(name: String)
        /// Son code de validation, à donner à une autre app.
        case code(SecretString)

        var id: String {
            switch self {
            case .editor: "editor"
            case .history: "history"
            case .sending: "sending"
            case .sendingAll: "sendingAll"
            case .renewing: "renewing"
            case .code: "code"
            }
        }
    }

    private var actions: ItemActions { ItemActions(vault, toasts) }

    /// Ouvre une saisie. Au-dessus de l'app, elle survit au verrouillage, qui referme cette fiche. Fiche déjà
    /// dans une feuille : iOS n'en pose pas une seconde à côté, la saisie s'ouvre donc d'ici.
    private func present(_ shared: AppSheet, or own: DetailSheet) {
        if UIApplication.shared.isPresenting { sheet = own } else { navigation.sheet = shared }
    }

    var body: some View {
        Group {
            if let item {
                page(item)
            } else if isMissing {
                ContentUnavailableView {
                    Label("Entrée introuvable", systemImage: "questionmark.folder")
                } description: {
                    Text("Elle a été effacée, ici ou sur un autre appareil.").formNote()
                }
            } else if let problem {
                ContentUnavailableView("Entrée illisible", systemImage: "exclamationmark.triangle.fill", description: Text(problem))
            } else {
                ProgressView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background { if close == nil { ForgeBackground(intensity: 0.5) } }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                if close == nil, let item { buttons(item) }
            }
        }
        .task(id: vault.version) { await load() }
        .sheet(item: $sheet) { sheet in
            switch sheet {
            case .editor(let item):
                ItemEditorView(item: item) { toasts.show("Modifications enregistrées") }
            case .history:
                ItemHistoryView(id: id)
            case .sending(let secret):
                SendEncryptedView(secret: secret.value, subject: secret.title)
            case .sendingAll(let summary):
                SendEncryptedView(item: summary)
            case .renewing(let name):
                RenewSecretView(id: id, name: name)
            case .code(let link):
                CodeQRView(link: link)
            }
        }
        .confirmsPurge(of: $purging, title: item?.title) { ids in actions.purge(ids) { leave() } }
    }

    private func leave() {
        if let close { close() } else { dismiss() }
    }

    private func load() async {
        guard vault.isOpen else { return }
        do {
            let found = try await vault.item(id)
            var identity: IdentitySummary?, project: String?
            switch found.payload {
            case .identity(let reference):
                identity = try? await vault.read { try $0.identity(id: reference.identity) }
            case .apiSecret(let secret):
                if let id = secret.project { project = try? await vault.read { try $0.project(id).name } }
            default:
                break
            }
            guard !Task.isCancelled else { return }
            (item, self.identity, self.project, isMissing, problem) = (found, identity, project, false, nil)
        } catch let error as KeyForgeError where error.code == .notFound {
            (item, isMissing) = (nil, true)
        } catch {
            // Une entrée déjà montrée n'est plus celle du coffre : ne pas la laisser croire à jour.
            if vault.isOpen, !Task.isCancelled { (item, problem) = (nil, error.localizedDescription) }
        }
    }

    // MARK: Page

    private func page(_ item: Item) -> some View {
        ScrollView {
            VStack(spacing: 18) {
                if close != nil {
                    HStack(spacing: 18) {
                        Spacer()
                        buttons(item)
                    }
                    .font(.title3)
                }
                header(item).entrance()
                if item.trashedAt != nil { trashNotice(item).entrance(delay: 0.04) }
                content(item).entrance(delay: 0.08)
                if let secret = item.secretToSend, item.trashedAt == nil {
                    Button {
                        Haptics.tap()
                        sheet = .sending(secret)
                    } label: {
                        Label("Envoyer avec Brocolis 🥦", systemImage: "paperplane.fill")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(EmberButtonStyle())
                    .accessibilityHint("Chiffre ce secret pour le paquet de clés d'un destinataire")
                    .entrance(delay: 0.12)
                }
                if item.canBeSent, item.trashedAt == nil {
                    Button { sendAll() } label: {
                        Label(
                            item.payload.kind == .document ? "Envoyer le fichier chiffré" : "Envoyer l'entrée entière",
                            systemImage: "shippingbox.fill"
                        ).wideLabel()
                    }
                    .buttonStyle(.bordered)
                    .tint(.ember)
                }
                if case .apiSecret(let secret) = item.payload, item.trashedAt == nil {
                    let name = secret.name.isEmpty ? item.title : secret.name
                    Button { present(.renewSecret(id, name: name), or: .renewing(name: name)) } label: {
                        Label("Renouveler ce secret", systemImage: "arrow.triangle.2.circlepath").wideLabel()
                    }
                    .buttonStyle(.bordered)
                    .tint(.ember)
                }
                footer(item)
            }
            .padding(20)
            .forgeColumn()
        }
    }

    private func header(_ item: Item) -> some View {
        VStack(spacing: 10) {
            ItemBadge(kind: item.payload.kind, title: item.title, side: 84)
                .shadow(color: .ember.opacity(0.45), radius: 18)
            Text(item.title.isEmpty ? "Sans titre" : item.title)
                .font(.title2.weight(.bold))
                .multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader)
            HStack(spacing: 8) {
                Text(item.payload.kind.label).foregroundStyle(Color.textSecondary)
                if item.favorite {
                    Image(systemName: "star.fill").foregroundStyle(Color.gold).accessibilityLabel("Favori")
                }
                if item.archived {
                    Label("Archivée", systemImage: "archivebox.fill").foregroundStyle(Color.textSecondary)
                }
            }
        }
    }

    private func trashNotice(_ item: Item) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Label("Cette entrée est à la corbeille. Elle s'effacera trente jours après y être entrée.", systemImage: "trash")
                .font(.subheadline)
            Button { actions.putBack([id]) } label: { Text("Remettre en place").barLabel() }.buttonStyle(.bordered).tint(.ember)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    @ViewBuilder
    private func content(_ item: Item) -> some View {
        // Ces deux types ont leur propre carte ; le reste de la fiche suit.
        switch item.payload {
        case .recovery(let codes): RecoveryCodesCard(item: item.id, codes: codes, isLocked: item.trashedAt != nil)
        case .document: DocumentCard(item: item)
        default: EmptyView()
        }
        let fields = item.displayFields(identity: identity, project: project, withContent: !item.hasOwnCard)
        if !fields.isEmpty {
            VStack(alignment: .leading, spacing: 16) {
                ForEach(fields) { field in
                    if field.id > 0 { Divider().overlay(Color.line) }
                    if field.kind == .code {
                        OneTimeCodeCard(source: .item(item.id))
                    } else {
                        SecretField(item: item.id, field: field)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .forgeCard()
        } else if !item.hasOwnCard {
            Text("Cette entrée est vide.").foregroundStyle(Color.textSecondary).forgeCard()
        }
    }

    private func footer(_ item: Item) -> some View {
        VStack(spacing: 4) {
            if vault.vaults.count > 1, let home = vault.vaults.first(where: { $0.id == item.vault }) {
                Label("Coffre «\u{A0}\(home.details.name)\u{A0}»", systemImage: home.details.symbol)
            }
            Text("Créée le \(item.createdAt.formatted(date: .long, time: .omitted))")
            if let date = item.modifiedAt { Text("Modifiée le \(date.formatted(date: .long, time: .shortened))") }
        }
        .font(.caption)
        .multilineTextAlignment(.center)
        .foregroundStyle(Color.textSecondary)
    }

    // MARK: Actions

    @ViewBuilder
    private func buttons(_ item: Item) -> some View {
        if item.trashedAt == nil {
            Button { edit() } label: { Text("Modifier").tapTarget() }
        }
        Menu { menu(item) } label: { Image(systemName: "ellipsis.circle").tapTarget() }
            .accessibilityLabel("Plus d'actions")
    }

    @ViewBuilder
    private func menu(_ item: Item) -> some View {
        if item.trashedAt != nil {
            Button { actions.putBack([id]) } label: { Label("Remettre en place", systemImage: "arrow.uturn.backward") }
            Button { sheet = .history } label: { Label("Historique", systemImage: "clock.arrow.circlepath") }
            Button(role: .destructive) { purging = [id] } label: {
                Label("Effacer définitivement", systemImage: "trash.slash")
            }
        } else {
            Button { actions.setFavorite([id], !item.favorite) } label: {
                Label(item.favorite ? "Retirer des favoris" : "Ajouter aux favoris", systemImage: item.favorite ? "star.slash" : "star")
            }
            Button { sheet = .history } label: { Label("Historique", systemImage: "clock.arrow.circlepath") }
            if item.codeLink != nil {
                Button { showCode() } label: { Label("Afficher le QR code", systemImage: "qrcode") }
            }
            Button { actions.duplicate(id) } label: { Label("Dupliquer", systemImage: "plus.square.on.square") }
            MoveMenu(ids: [id], home: item.vault)
            Button { actions.setArchived([id], !item.archived) } label: {
                Label(item.archived ? "Sortir des archives" : "Archiver", systemImage: "archivebox")
            }
            Button(role: .destructive) { actions.trash([id]) { leave() } } label: {
                Label("Supprimer", systemImage: "trash")
            }
        }
    }

    private func sendAll() {
        Haptics.tap()
        Task {
            do { sheet = .sendingAll(try await vault.read { [id] in try $0.itemSummary(id: id) }) } catch { toasts.show(error) }
        }
    }

    /// Relu une fois autorisé : le QR code porte la clé de tous les codes à venir.
    private func showCode() {
        Task {
            guard await vault.authorize(.reveal, reason: "Affichez le QR code de ces codes") else { return }
            do {
                guard let link = try await vault.item(id).codeLink else { return }
                sheet = .code(link)
                await vault.noteSecretAccess(id)
            } catch {
                toasts.show(error)
            }
        }
    }

    /// L'éditeur contient les secrets de l'entrée : l'ouvrir, c'est les montrer.
    private func edit() {
        Task {
            guard await vault.authorize(.reveal, reason: "Modifiez cette entrée") else { return }
            do {
                let item = try await vault.item(id)
                present(.editItem(item), or: .editor(item))
                await vault.noteSecretAccess(id)
            } catch {
                toasts.show(error)
            }
        }
    }
}

/// Un secret choisi pour être envoyé.
struct SecretToSend: Identifiable {
    let id = UUID()
    var value: SecretString
    var title: String?
}

private extension Item {
    /// Vrai si une carte à part montre son contenu.
    var hasOwnCard: Bool {
        switch payload {
        case .recovery, .document: true
        default: false
        }
    }

    /// Une identité n'est qu'un renvoi : elle a ses propres écrans.
    var canBeSent: Bool { payload.kind != .identity }

    /// Le secret que l'on envoie en texte, lisible par KeyForge 1, le site et les apps Brocolis.
    var secretToSend: SecretToSend? {
        let secret: SecretString = switch payload {
        case .login(let login): login.password
        case .secureNote(let note): note.content
        case .apiSecret(let secret): secret.value
        default: ""
        }
        return secret.isEmpty ? nil : SecretToSend(value: secret, title: title.isEmpty ? nil : title)
    }
}

// MARK: - Codes de secours

/// Les codes de secours, à cocher quand ils ont servi.
struct RecoveryCodesCard: View {
    let item: UUID
    let codes: RecoveryCodes
    /// À la corbeille : ils se lisent, sans plus.
    var isLocked = false
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dynamicTypeSize) private var typeSize
    /// Quand les codes ont été montrés. `nil` : ils sont masqués.
    @State private var revealedAt: Date?

    private var isShown: Bool { revealedAt != nil || settings.policy.showsSecretsAtOnce }
    private var left: Int { codes.codes.filter { $0.usedAt == nil }.count }
    private var actions: ItemActions { ItemActions(vault, toasts) }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            AdaptiveRow(column: .leading) {
                Label(codes.service.isEmpty ? "Codes de secours" : codes.service, systemImage: "lifepreserver.fill")
                    .font(.headline)
                Spacer(minLength: 0)
                Text(left == 0 ? "Tous utilisés" : "\(left) sur \(codes.codes.count) encore valables")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(left == 0 ? Color.danger : left <= 2 ? Color.warning : Color.textSecondary)
                    .multilineTextAlignment(typeSize.isAccessibilitySize ? .leading : .trailing)
            }
            if left == 0, !codes.codes.isEmpty {
                Text("Demandez une nouvelle liste au service, puis remplacez celle-ci avec «\u{A0}Modifier\u{A0}».")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
            }
            VStack(spacing: 0) {
                ForEach(codes.codes.indices, id: \.self) { index in
                    if index > 0 { Divider().overlay(Color.line) }
                    row(index, codes.codes[index])
                }
            }
            VStack(spacing: 12) {
                if !settings.policy.showsSecretsAtOnce {
                    Button(action: toggle) {
                        Label(isShown ? "Masquer" : "Afficher", systemImage: isShown ? "eye.slash" : "eye").wideLabel()
                    }
                }
                if left > 0, !isLocked {
                    Button(action: takeNext) { Label("Utiliser un code", systemImage: "doc.on.doc").wideLabel() }
                        .accessibilityHint("Copie le premier code encore valable et le coche")
                }
            }
            .buttonStyle(.bordered)
            .tint(.ember)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .task(id: revealedAt) {
            guard revealedAt != nil else { return }
            try? await Task.sleep(for: .seconds(settings.policy.revealTimeout))
            if !Task.isCancelled { revealedAt = nil }
        }
    }

    private func row(_ index: Int, _ code: RecoveryCode) -> some View {
        let isUsed = code.usedAt != nil
        return HStack(spacing: 12) {
            Button {
                Haptics.selection()
                actions.run { try await vault.setRecoveryCode(index, code.code, of: item, isUsed: !isUsed) }
            } label: {
                AnimatedCheck(checked: isUsed).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
            }
            .disabled(isLocked)
            .accessibilityLabel("Code \(index + 1)")
            .accessibilityValue(isUsed ? "Utilisé" : "Encore valable")
            .accessibilityHint(isUsed ? "Le remet parmi les codes valables" : "Le marque comme utilisé")
            VStack(alignment: .leading, spacing: 2) {
                Text(isShown ? code.code.value.breakable : String(repeating: "•", count: min(code.code.value.count, 12)))
                    .font(.system(.body, design: .monospaced).weight(.semibold))
                    .foregroundStyle(isUsed ? Color.textSecondary : Color.textPrimary)
                    .spoken("Valeur du code \(index + 1)", isShown ? code.code.value : "Masqué", isSpelled: isShown)
                if let usedAt = code.usedAt {
                    Text("Utilisé le \(usedAt.formatted(date: .abbreviated, time: .omitted))")
                        .font(.caption)
                        .foregroundStyle(Color.textSecondary)
                }
            }
            Spacer(minLength: 0)
            if !isUsed {
                Button {
                    Task { await vault.copySecret(code.code, of: item, settings, toasts) }
                } label: {
                    Image(systemName: "doc.on.doc").foregroundStyle(Color.gold)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("Copier le code \(index + 1)")
            }
        }
        .buttonStyle(.borderless)
        .padding(.vertical, 2)
    }

    private func toggle() {
        Haptics.tap()
        guard revealedAt == nil else { return revealedAt = nil }
        Task {
            guard await vault.authorize(.reveal, reason: "Affichez ces codes") else { return }
            revealedAt = Date()
            await vault.noteSecretAccess(item)
        }
    }

    /// Autorisé d'abord : un code coché sans avoir été copié serait perdu.
    private func takeNext() {
        Task {
            guard await vault.authorize(.copy, reason: "Copiez un code de secours") else { return }
            actions.run {
                let code = try await vault.takeRecoveryCode(of: item)
                Clipboard.copy(code, policy: settings.policy)
                Haptics.success()
                toasts.show("Code copié et coché", symbol: "lifepreserver.fill")
            }
        }
    }
}
