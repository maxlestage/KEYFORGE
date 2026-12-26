import SwiftUI

/// Chiffre un texte, une entrée ou un fichier pour un contact, ou pour un paquet de clés que l'on colle.
/// Une feuille complète, avec sa propre navigation.
struct SendEncryptedView: View {
    private let start: SendPane.Start
    private let subject: String?

    /// Un texte, à saisir ou déjà choisi. `subject` : ce dont c'est le secret. `contact` : à qui.
    init(secret: SecretString = "", subject: String? = nil, contact: UUID? = nil) {
        start = SendPane.Start(text: secret, contact: contact)
        self.subject = subject
    }

    /// Une entrée du coffre, tout entière. Un document part comme un fichier.
    init(item: ItemSummary) {
        start = SendPane.Start(item: item)
        subject = item.title
    }

    var body: some View {
        SendPane(start: start, subject: subject)
            .toolSheet(subject.map { "Envoyer «\u{A0}\($0)\u{A0}»" } ?? "Envoyer avec Brocolis 🥦")
    }
}

private struct SendPane: View {
    struct Start {
        var text: SecretString = ""
        var item: ItemSummary?
        var contact: UUID?
    }

    private enum Kind: Hashable {
        case text, item, file

        static let choices: [(value: Kind, label: String)] = [(.text, "Texte"), (.item, "Entrée"), (.file, "Fichier")]
    }

    private enum Sheet: Identifiable {
        case pickItem, compare(ContactSummary), expiry(IdentitySummary)

        var id: String {
            switch self {
            case .pickItem: "entrée"
            case .compare(let contact): contact.id.uuidString
            case .expiry(let identity): identity.id.uuidString
            }
        }
    }

    let start: Start
    let subject: String?
    @Environment(VaultStore.self) private var vault
    @State private var hasStarted = false
    @State private var kind = Kind.text
    @State private var text: SecretString = ""
    /// Un secret venu d'une fiche ne s'affiche que si on le demande.
    @State private var isHidden = false
    @State private var item: ItemSummary?
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var file: PickedFile?
    @State private var contacts: [ContactSummary] = []
    /// Le contact choisi, à la place d'un paquet.
    @State private var chosen: UUID?
    @State private var bundle = ""
    @State private var info: BundleInfo?
    /// Le nom d'un nouveau contact.
    @State private var name = ""
    @State private var senders: [IdentitySummary] = []
    /// L'identité Brocolis a expiré, et aucune autre n'envoie.
    @State private var expired: IdentitySummary?
    /// De la plus récente à la plus ancienne.
    @State private var sessions: [ShareSessionSummary] = []
    /// L'expéditeur que l'utilisateur a choisi.
    @State private var picked: UUID?
    @State private var delivery = MessageDelivery.standalone
    @State private var result: SealedMessage?
    @State private var sheet: Sheet?

    private var contact: ContactSummary? { contacts.first { $0.id == chosen } }

    /// Le choix de l'utilisateur, sinon l'identité que ce contact connaît déjà.
    private var sender: UUID? {
        senders.first { $0.id == picked }?.id ?? senders.sender(to: chosen ?? info?.contact, sessions: sessions)
    }

    private var isReady: Bool {
        let hasContent = switch kind {
        case .text: !text.isEmpty
        case .item: item != nil
        case .file: file != nil
        }
        return expired == nil && hasContent && (contact != nil || chosen == nil && info != nil)
    }

    var body: some View {
        ForgePage {
            PQBadge().entrance()
            if let result { SealedCard(result: result) { reset() } } else { form }
        }
        .animation(.spring(response: 0.5, dampingFraction: 0.82), value: result?.token)
        .onAppear(perform: begin)
        .onDisappear { WorkFolder.remove(result?.file) }
        .task(id: vault.version) { await load() }
        .sheet(item: $sheet) { sheet in
            switch sheet {
            case .pickItem: ItemPicker { item = $0 }
            case .compare(let contact): CompareFingerprintView(contact: contact)
            case .expiry(let identity): IdentityExpiryView(identity: identity)
            }
        }
    }

    private func begin() {
        guard !hasStarted else { return }
        hasStarted = true
        (text, item, chosen) = (start.text, start.item, start.contact)
        isHidden = !text.isEmpty
        if item != nil { kind = .item }
    }

    private func reset() {
        WorkFolder.remove(result?.file)
        (result, text, isHidden, item, file) = (nil, "", false, nil, nil)
    }

    private func load() async {
        guard vault.isOpen else { return }
        guard let (known, own, current, talks) = try? await vault.read({
            (try $0.contacts(), try $0.senders(), try $0.currentIdentity(), try $0.shareSessions())
        }), !Task.isCancelled else { return }
        contacts = known.filter { $0.status != .revoked }
        (senders, expired, sessions) = (own, own.isEmpty ? current : nil, talks)
        // Révoqué ou supprimé entre-temps.
        if !contacts.contains(where: { $0.id == chosen }) { chosen = nil }
    }

    // MARK: Le formulaire

    @ViewBuilder
    private var form: some View {
        content.entrance(delay: 0.04)
        recipient.entrance(delay: 0.08)
        ForgeSection(title: "Le message", symbol: "envelope.badge.shield.half.filled") {
            if let expired {
                RemarkLine.warning("Votre identité «\u{A0}\(expired.name)\u{A0}» a expiré\u{A0}: elle n'envoie plus. Changez son échéance ici, ou renouvelez-la dans Identités.")
                Button { sheet = .expiry(expired) } label: {
                    Label("Changer l'échéance", systemImage: "calendar.badge.clock").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
            }
            if senders.count > 1 {
                CardPicker(title: "Envoyer avec", selection: Binding(get: { sender }, set: { picked = $0 })) {
                    ForEach(senders) { Text($0.name).tag(Optional($0.id)) }
                }
            }
            Toggle(isOn: Binding(
                get: { delivery == .conversation }, set: { delivery = $0 ? .conversation : .standalone }
            )) {
                Text("Continuer la conversation").font(.subheadline)
            }
            .tint(.ember)
            ForgeNote(delivery == .conversation
                ? "Une clé neuve à chaque message. Le destinataire doit avoir KeyForge 2 ou une app Brocolis."
                : "Message autonome\u{A0}: KeyForge 1, le site et les apps Brocolis l'ouvrent aussi.")
            WorkButton(title: "Chiffrer en post-quantique", symbol: "lock.shield.fill", isEnabled: isReady) { try await encrypt() }
            ForgeNote("X25519 + ML-KEM-768, puis AES-256-GCM. Votre identité reste cachée dans le message\u{A0}: seul le destinataire la découvre.")
        }
        .entrance(delay: 0.12)
    }

    private var content: some View {
        ForgeSection(title: "Le secret", symbol: "key.fill") {
            KindPicker(title: "Ce que vous envoyez", choices: Kind.choices, selection: $kind)
            switch kind {
            case .text:
                if isHidden {
                    // Empilés plus tôt qu'ailleurs : le bouton ne tiendrait plus sur une ligne.
                    let isStacked = typeSize > .xLarge
                    let layout = isStacked
                        ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12)) : AnyLayout(HStackLayout(spacing: 12))
                    layout {
                        Label(subject.map { "Le secret de «\u{A0}\($0)\u{A0}»" } ?? "Le secret choisi", systemImage: "lock.fill")
                            .font(.subheadline.weight(.semibold))
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Button { reveal() } label: {
                            if isStacked { Text("Voir ou modifier").wideLabel() } else { Text("Voir ou modifier").barLabel() }
                        }
                            .buttonStyle(.bordered)
                            .tint(.ember)
                    }
                } else {
                    TokenEditor(text: $text.value, placeholder: "Un mot de passe, un code, une note…", minHeight: 80)
                }
            case .item:
                if let item {
                    ForgeRowLabel(title: item.title, detail: item.kind.label, symbol: item.kind.symbol)
                }
                Button { sheet = .pickItem } label: {
                    Label(item == nil ? "Choisir une entrée" : "En choisir une autre", systemImage: "lock.shield").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
                ForgeNote(item?.kind == .document
                    ? "Le fichier part chiffré, à côté du message qui l'ouvre."
                    : "Une copie de tout son contenu, notes et champs compris. Ni ses étiquettes, ni son dossier, ni son historique.")
            case .file:
                FilePickButton(file: $file)
                ForgeNote("Vous enverrez deux choses\u{A0}: le fichier chiffré, et le message qui l'ouvre. Il faut KeyForge 2 pour le lire.")
            }
        }
    }

    private var recipient: some View {
        ForgeSection(title: "Le destinataire", symbol: "person.badge.key.fill") {
            if !contacts.isEmpty {
                CardPicker(title: "Contact", selection: $chosen) {
                    Text("Un nouveau paquet").tag(UUID?.none)
                    ForEach(contacts) { contact in
                        Label(contact.name, systemImage: contact.status.symbol).tag(Optional(contact.id))
                    }
                }
            }
            if let contact {
                FactRow(title: "Empreinte", value: contact.fingerprint, symbol: "touchid", isCode: true)
                if contact.status == .unverified {
                    RemarkLine.warning("Vous n'avez jamais comparé cette empreinte\u{A0}: rien ne prouve que ce paquet vient de \(contact.name).")
                    Button { sheet = .compare(contact) } label: {
                        Label("Comparer l'empreinte", systemImage: "person.2.fill").wideLabel()
                    }
                    .buttonStyle(.bordered)
                    .tint(.ember)
                }
            } else {
                BundleEntry(
                    text: $bundle, info: $info, placeholder: "Collez le paquet de clés que le destinataire vous a partagé"
                )
                if let info {
                    if let known = contacts.first(where: { $0.id == info.contact }) {
                        RemarkLine("Déjà dans vos contacts\u{A0}: \(known.name)", symbol: "person.crop.circle.badge.checkmark", color: .success)
                    } else if info.identity != nil {
                        RemarkLine("C'est votre propre paquet\u{A0}: vous seul ouvrirez ce message.", symbol: "person.fill", color: .gold)
                    } else {
                        WellField(title: "Son nom, pour vos contacts", text: $name, capitalization: .words)
                        ForgeNote("Il rejoindra vos contacts. Comparez ensuite son empreinte de vive voix.")
                    }
                } else {
                    WorkButton(title: "Pour moi, en essai", symbol: "person.fill", isQuiet: true) {
                        bundle = try await vault.change(.none) { try $0.identityPublicKey(id: $0.ensureIdentity().id) }
                    }
                }
            }
        }
    }

    // MARK: Faire

    private func reveal() {
        Task {
            guard await vault.authorize(.reveal, reason: "Affichez ce secret") else { return }
            withAnimation(.snappy) { isHidden = false }
        }
    }

    private func encrypt() async throws {
        let content: ShareContent
        var picked: PickedFile?
        switch kind {
        case .text: content = .text(text)
        case .item:
            guard let item else { return }
            content = .item(item.id)
        case .file:
            guard let file else { return }
            content = .file(file.url, mime: file.mime)
            picked = file
        }
        let to = chosen.map(ShareRecipient.contact) ?? .bundle(bundle, name: name)
        guard await vault.authorize(.share, reason: "Envoyez ce secret") else { return }
        let folder = try WorkFolder.make()
        do {
            let (sender, delivery, picked) = (sender, delivery, picked)
            let sealed = try await vault.keepingOpen {
                try await vault.change(.none) { session in
                    let seal = {
                        try session.seal(content, for: to, from: sender, delivery: delivery, directory: folder)
                    }
                    return if let picked { try picked.access { _ in try seal() } } else { try seal() }
                }
            }
            if sealed.file == nil { try? FileManager.default.removeItem(at: folder) }
            // Le secret n'a plus rien à faire ici.
            text = ""
            Haptics.success()
            withAnimation(.spring) { result = sealed }
        } catch {
            try? FileManager.default.removeItem(at: folder)
            throw error
        }
    }
}

/// Le message chiffré, et le fichier qui l'accompagne s'il y en a un.
private struct SealedCard: View {
    let result: SealedMessage
    let again: () -> Void

    var body: some View {
        VStack(spacing: 16) {
            AnimatedCheck(checked: true, size: 64)
            Text("Chiffré pour \(result.contact.name)")
                .font(.headline)
                .multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader)
            FactRow(title: "Empreinte", value: result.contact.fingerprint, symbol: "touchid", isCode: true)
            if result.isUnverified {
                RemarkLine.warning("Comparez cette empreinte de vive voix avec \(result.contact.name)\u{A0}: sans cela, le message a pu être chiffré pour quelqu'un d'autre.")
            }
            if result.isBundleOld {
                RemarkLine.warning("Ce paquet de clés est ancien. Si le message ne s'ouvre pas, demandez-en un neuf.", symbol: "clock.badge.exclamationmark.fill")
            }
            if let file = result.file {
                VStack(spacing: 10) {
                    ForgeNote("1. Le fichier chiffré, par n'importe quel canal. Gardez son nom.")
                    ShareLink(item: file) {
                        Label("Partager le fichier", systemImage: "doc.badge.arrow.up.fill").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(EmberButtonStyle())
                    ForgeNote("2. Le message qui l'ouvre.")
                }
            } else {
                ForgeNote("Envoyez-le par n'importe quel canal\u{A0}: seul son appareil pourra l'ouvrir, une seule fois.")
            }
            PublicTextBlock(text: result.token, name: "Message chiffré")
            ShareLink(item: result.token) {
                Label("Partager le message", systemImage: "paperplane.fill").frame(maxWidth: .infinity)
            }
            .buttonStyle(EmberButtonStyle())
            CopyPublicButton(text: result.token, done: "Message chiffré copié")
            Button(action: again) { Text("Envoyer autre chose").tapTarget() }
        }
        .forgeCard()
        .transition(.scale(scale: 0.92).combined(with: .opacity))
    }
}

/// Une entrée du coffre à choisir. Celles qui ne sont qu'un renvoi vers une identité ne s'envoient pas.
private struct ItemPicker: View {
    private struct Query: Equatable {
        var text: String
        var version: VaultVersion
    }

    let onPick: (ItemSummary) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss
    @State private var search = ""
    @State private var items: [ItemSummary]?
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            List {
                if let problem { ErrorLine(message: problem).listRowBackground(Color.surface) }
                ForEach(items ?? []) { item in
                    Button {
                        onPick(item)
                        dismiss()
                    } label: {
                        ForgeRowLabel(
                            title: item.title, detail: item.subtitle.isEmpty ? item.kind.label : item.subtitle,
                            symbol: item.kind.symbol
                        )
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .listRowBackground(Color.surface)
                }
                if let items, items.isEmpty {
                    Text(search.isEmpty ? "Le coffre n'a pas encore d'entrée à envoyer." : "Aucune entrée ne correspond.")
                        .foregroundStyle(Color.textSecondary)
                        .listRowBackground(Color.clear)
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color.ink)
            .searchable(text: $search, prompt: "Rechercher une entrée")
            .navigationTitle("Quelle entrée\u{202F}?")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Annuler") { dismiss() }
                }
            }
        }
        .presentationDragIndicator(.visible)
        .task(id: Query(text: search, version: vault.version)) { await load() }
    }

    private func load() async {
        guard vault.isOpen else { return }
        let text = search.trimmingCharacters(in: .whitespaces)
        let query = ItemQuery(filter: ItemFilter(state: .active), sort: text.isEmpty ? .title : .relevance, text: text)
        do {
            let found = try await vault.items(query).filter { $0.kind != .identity }
            if !Task.isCancelled { (items, problem) = (found, nil) }
        } catch {
            if vault.isOpen, !Task.isCancelled { problem = error.localizedDescription }
        }
    }
}
