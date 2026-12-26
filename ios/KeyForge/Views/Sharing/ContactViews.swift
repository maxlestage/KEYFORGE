import SwiftUI

// Les contacts : ajouter, comparer, renouveler, révoquer.

/// La fiche d'un contact.
struct ContactDetailView: View {
    private enum Sheet: Identifiable {
        case send, compare, bundle, rename
        var id: Self { self }
    }

    let id: UUID
    /// La fiche n'a plus d'objet.
    let close: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var contact: ContactSummary?
    @State private var sessions: [ShareSessionSummary] = []
    /// Le nom de chaque identité d'ici, quand il y en a plusieurs.
    @State private var devices: [UUID: String] = [:]
    @State private var problem: String?
    @State private var sheet: Sheet?
    @State private var isConfirmingRevocation = false
    @State private var isConfirmingDeletion = false
    @State private var isForgettingKey = false

    var body: some View {
        Group {
            if let contact {
                page(contact)
            } else if let problem {
                ErrorLine(message: problem).padding(20).forgeColumn()
            } else {
                ProgressView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task(id: vault.version) { await load() }
    }

    private func page(_ contact: ContactSummary) -> some View {
        ForgePage {
            header(contact).entrance()
            switch contact.status {
            case .unverified:
                VStack(spacing: 14) {
                    RemarkLine.warning("Rien ne prouve encore que ce paquet vient de \(contact.name)\u{A0}: il a pu être remplacé en chemin. Comparez vos empreintes de vive voix, une fois.")
                    Button { sheet = .compare } label: {
                        Label("Comparer l'empreinte", systemImage: "person.2.fill").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(EmberButtonStyle())
                }
                .forgeCard()
            case .revoked:
                RemarkLine.warning("Contact révoqué\u{A0}: plus rien ne lui est envoyé, et ses messages sont refusés.", symbol: "nosign").forgeCard()
            case .verified:
                EmptyView()
            }
            facts(contact).forgeCard()
            if !sessions.isEmpty {
                ForgeSection(title: "Conversations", symbol: "bubble.left.and.bubble.right.fill") {
                    ForEach(sessions) { SessionRow(session: $0, name: contact.name, device: devices[$0.identity]) }
                }
            }
            management(contact)
        }
        .sheet(item: $sheet) { sheet in
            switch sheet {
            case .send: SendEncryptedView(contact: contact.id)
            case .compare: CompareFingerprintView(contact: contact)
            case .bundle: UpdateBundleView(contact: contact)
            case .rename: RenameContactView(contact: contact)
            }
        }
        .confirmationDialog("Révoquer \(contact.name)\u{202F}?", isPresented: $isConfirmingRevocation, titleVisibility: .visible) {
            Button("Révoquer", role: .destructive) {
                perform("Contact révoqué", symbol: "nosign") { try $0.revokeContact(id: contact.id) }
            }
        } message: {
            Text("Plus rien ne lui sera envoyé et ses messages seront refusés. Le réintégrer demandera de comparer de nouveau son empreinte.")
        }
        .confirmationDialog("Oublier sa clé de signature\u{202F}?", isPresented: $isForgettingKey, titleVisibility: .visible) {
            Button("Oublier", role: .destructive) {
                perform("Clé de signature oubliée", symbol: "signature") { try $0.removeContactSigningKey(id: contact.id) }
            }
        } message: {
            Text("Une signature de \(contact.name) redeviendra celle d'un inconnu. Son paquet de clés et vos conversations ne changent pas.")
        }
        .confirmationDialog("Supprimer \(contact.name)\u{202F}?", isPresented: $isConfirmingDeletion, titleVisibility: .visible) {
            Button("Supprimer le contact et ses conversations", role: .destructive) { delete(contact) }
        } message: {
            Text("Pour ne plus rien recevoir de cette personne, révoquez-la plutôt\u{A0}: supprimée, elle redevient un expéditeur inconnu.")
        }
    }

    private func header(_ contact: ContactSummary) -> some View {
        VStack(spacing: 10) {
            Text(contact.name.first.map { String($0).uppercased() } ?? "?")
                .font(.largeTitle.weight(.heavy))
                .foregroundStyle(Color.onAccent)
                .minimumScaleFactor(0.5)
                .frame(width: 84, height: 84)
                .background(Circle().fill(Theme.ember))
                .shadow(color: .ember.opacity(0.45), radius: 18)
                .accessibilityHidden(true)
            Text(contact.name)
                .font(.title2.weight(.bold))
                .multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader)
            Label(contact.status.label, systemImage: contact.status.symbol)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(contact.status.color)
            if contact.status != .revoked {
                Button { sheet = .send } label: {
                    Label("Envoyer un secret", systemImage: "paperplane.fill").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
                .padding(.top, 6)
            }
        }
        .frame(maxWidth: .infinity)
    }

    private func facts(_ contact: ContactSummary) -> some View {
        VStack(spacing: 14) {
            FactRow(title: "Empreinte", value: contact.fingerprint, symbol: "touchid", isCode: true)
            if let key = contact.exchangeFingerprint {
                FactRow(title: "Clé d'échange", value: key, symbol: "key.horizontal.fill", isCode: true)
            }
            if let key = contact.signingFingerprint {
                FactRow(title: "Clé de signature", value: key, symbol: "signature", isCode: true)
            }
            if let date = contact.verifiedAt { fact("Vérifiée le", date, "checkmark.seal.fill") }
            fact("Paquet reçu le", contact.bundleAt, "shippingbox.fill")
            if let date = contact.lastMessageAt { fact("Dernier message", date, "envelope.fill") }
            fact("Ajouté le", contact.createdAt, "calendar")
        }
    }

    private func fact(_ title: String, _ date: Date, _ symbol: String) -> some View {
        FactRow(title: title, value: date.formatted(date: .long, time: .omitted), symbol: symbol)
    }

    private func management(_ contact: ContactSummary) -> some View {
        ForgeSection(title: "Gérer", symbol: "person.text.rectangle.fill") {
            if contact.status != .revoked {
                if contact.status == .verified {
                    ActionRow(title: "Comparer de nouveau l'empreinte", symbol: "person.2.fill") { sheet = .compare }
                }
                ActionRow(
                    title: "Nouveau paquet de clés", symbol: "shippingbox.fill",
                    detail: "S'il est ancien, ou si \(contact.name) a changé d'appareil."
                ) { sheet = .bundle }
            }
            ActionRow(title: "Renommer", symbol: "pencil") { sheet = .rename }
            if contact.signingFingerprint != nil {
                ActionRow(
                    title: "Oublier sa clé de signature", symbol: "signature", detail: "Ses signatures ne porteront plus son nom."
                ) { isForgettingKey = true }
            }
            if contact.status == .revoked {
                ActionRow(
                    title: "Réintégrer", symbol: "arrow.uturn.backward", detail: "Son empreinte sera à comparer de nouveau."
                ) {
                    perform("Contact réintégré, à vérifier", symbol: "arrow.uturn.backward") { try $0.reinstateContact(id: contact.id) }
                }
            } else {
                ActionRow(
                    title: "Révoquer", symbol: "nosign", detail: "Ne plus rien lui envoyer, ni recevoir de lui.", isDestructive: true
                ) { isConfirmingRevocation = true }
            }
            ActionRow(title: "Supprimer", symbol: "trash", isDestructive: true) { isConfirmingDeletion = true }
        }
    }

    private func load() async {
        guard vault.isOpen else { return }
        let id = id
        do {
            let (found, own, devices) = try await vault.read { session in
                (try session.contact(id: id), try session.shareSessions().filter { $0.contact == id }, try session.deviceNames())
            }
            guard !Task.isCancelled else { return }
            self.devices = devices
            withAnimation(contact == nil ? nil : .snappy) { (contact, sessions, problem) = (found, own, nil) }
        } catch let error as KeyForgeError where error.code == .notFound && contact != nil {
            // Il vient d'être supprimé : la fiche se ferme.
        } catch {
            if vault.isOpen, !Task.isCancelled { (contact, problem) = (nil, error.localizedDescription) }
        }
    }

    private func delete(_ contact: ContactSummary) {
        Task {
            guard await vault.authorize(.delete, reason: "Supprimez ce contact") else { return }
            perform("Contact supprimé", symbol: "trash.fill", then: close) { try $0.deleteContact(id: contact.id) }
        }
    }

    private func perform(
        _ done: String, symbol: String, then: @escaping () -> Void = {},
        _ body: @escaping @Sendable (KeyForgeSession) throws -> Void
    ) {
        toasts.perform(done, symbol: symbol) {
            try await vault.change(.none, body)
            then()
        }
    }
}

// MARK: - Le paquet de clés

/// Où l'on donne un paquet de clés : collé, ou scanné sur l'écran de son propriétaire. Dit ce qu'il contient.
struct BundleEntry: View {
    @Binding var text: String
    /// Ce que dit le paquet. `nil` : vide ou illisible.
    @Binding var info: BundleInfo?
    var placeholder = "Collez son paquet de clés"
    @Environment(VaultStore.self) private var vault
    @State private var problem: String?
    @State private var isScanning = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            TokenEditor(text: $text, placeholder: placeholder, minHeight: 90)
            AdaptiveRow {
                Button {
                    do {
                        text = try Picked.pasted()
                    } catch {
                        problem = error.localizedDescription
                    }
                } label: {
                    Label("Coller", systemImage: "doc.on.clipboard").wideLabel()
                }
                Button { isScanning = true } label: {
                    Label("Scanner", systemImage: "qrcode.viewfinder").wideLabel()
                }
            }
            .buttonStyle(.bordered)
            .tint(.ember)
            if let problem { ErrorLine(message: problem) }
            if let info { FactRow(title: "Empreinte", value: info.fingerprint, symbol: "touchid", isCode: true) }
        }
        .task(id: text) { await read() }
        .sheet(isPresented: $isScanning) { BundleScanner { text = $0 } }
    }

    private func read() async {
        let typed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        (info, problem) = (nil, nil)
        guard !typed.isEmpty else { return }
        do {
            let found = try await vault.read { try $0.readBundle(text: typed) }
            if !Task.isCancelled { withAnimation(.snappy) { info = found } }
        } catch {
            if !Task.isCancelled { withAnimation(.snappy) { problem = error.localizedDescription } }
        }
    }
}

/// L'appareil photo, sur le QR code qu'un autre appareil affiche dans « Mon paquet de clés ».
struct BundleScanner: View {
    let onCode: (String) -> Void

    var body: some View {
        QRScannerSheet(
            hint: "Sur l'autre appareil\u{A0}: KeyForge, Partage, Mon paquet de clés, puis un appui sur le QR code pour l'agrandir.",
            unavailable: "Cet appareil ne peut pas scanner de QR code\u{A0}: collez le paquet de clés.", onCode: onCode
        )
    }
}

/// Un nouveau contact, depuis son paquet de clés.
struct AddContactView: View {
    /// La clé d'échange d'un message reçu, quand on ajoute son expéditeur.
    var expected: String?
    let onAdded: (UUID) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var info: BundleInfo?
    @State private var name = ""
    /// Le contact qui a déjà ce paquet.
    @State private var known: ContactSummary?

    var body: some View {
        ForgeSheet(title: "Nouveau contact") {
            ForgeSection(title: "Son paquet de clés", symbol: "shippingbox.fill") {
                ForgeNote("Demandez-le par n'importe quel canal. Il se trouve dans son KeyForge, Partage, Mon paquet de clés, ou dans son app Brocolis.")
                BundleEntry(text: $text, info: $info)
                if let info, let expected {
                    if info.exchangeFingerprint == expected {
                        RemarkLine("C'est bien la clé qui a écrit ce message.", symbol: "checkmark.circle.fill", color: .success)
                    } else {
                        RemarkLine.warning("Ce n'est pas la clé qui a écrit ce message.")
                    }
                }
                if let known {
                    RemarkLine.warning("Ce paquet est déjà celui de \(known.name)\(known.status == .revoked ? ", que vous avez révoqué" : "").", symbol: "person.crop.circle.badge.checkmark")
                } else if info?.identity != nil {
                    RemarkLine.warning("C'est votre propre paquet\u{A0}: ce contact, ce sera vous.", symbol: "person.fill")
                }
            }
            if info != nil {
                ForgeSection(title: "Son nom", symbol: "person.fill") {
                    if let known {
                        Button {
                            dismiss()
                            onAdded(known.id)
                        } label: {
                            Label("Voir \(known.name)", systemImage: "person.crop.circle").wideLabel()
                        }
                        .buttonStyle(.bordered)
                        .tint(.ember)
                    } else {
                        WellField(title: "Son nom", text: $name, capitalization: .words)
                        WorkButton(
                            title: "Ajouter", symbol: "person.badge.plus",
                            isEnabled: !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        ) { try await add() }
                        ForgeNote("Il restera à comparer son empreinte, de vive voix.")
                    }
                }
            }
        }
        .task(id: info) {
            let contact = info?.contact
            known = nil
            guard let contact else { return }
            known = try? await vault.read { try $0.contact(id: contact) }
        }
    }

    private func add() async throws {
        let name = name, text = text
        let id = try await vault.change(.none) { try $0.addContact(name: name, bundle: text) }
        Haptics.success()
        toasts.show("Contact ajouté", symbol: "person.badge.plus")
        dismiss()
        onAdded(id)
    }
}

/// Un paquet renouvelé, ou celui d'un nouvel appareil.
struct UpdateBundleView: View {
    let contact: ContactSummary
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var info: BundleInfo?
    @State private var isConfirming = false

    private var isSameIdentity: Bool { info?.fingerprint == contact.fingerprint }

    var body: some View {
        ForgeSheet(title: "Nouveau paquet") {
            ForgeSection(title: "Le paquet de \(contact.name)", symbol: "shippingbox.fill") {
                ForgeNote("Celui que vous avez date du \(contact.bundleAt.formatted(date: .long, time: .omitted)). Un paquet se renouvelle chaque semaine\u{202F}; trop ancien, il peut ne plus servir.")
                BundleEntry(text: $text, info: $info)
            }
            if info != nil {
                if isSameIdentity {
                    ForgeSection(title: "Même identité", symbol: "checkmark.seal.fill") {
                        ForgeNote("L'empreinte n'a pas changé\u{A0}: votre vérification est gardée.")
                        WorkButton(title: "Remplacer le paquet", symbol: "shippingbox.fill") { try await update(.refuse) }
                    }
                } else if let info {
                    ForgeSection(title: "Ce n'est plus la même identité", symbol: "exclamationmark.triangle.fill") {
                        FactRow(title: "Avant", value: contact.fingerprint, symbol: "touchid", isCode: true)
                        FactRow(title: "Maintenant", value: info.fingerprint, symbol: "touchid", isCode: true)
                        RemarkLine.warning("\(contact.name) a pu changer d'appareil. Quelqu'un a pu aussi se faire passer pour lui\u{A0}: demandez-lui de vive voix avant d'accepter.")
                        Button(role: .destructive) { isConfirming = true } label: {
                            Label("Accepter la nouvelle identité", systemImage: "person.badge.key.fill").wideLabel()
                        }
                        .buttonStyle(.bordered)
                        .tint(.danger)
                    }
                }
            }
        }
        .confirmationDialog("Accepter une autre identité\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible) {
            Button("Accepter", role: .destructive) {
                Task {
                    do { try await update(.accept) } catch { toasts.show(error) }
                }
            }
        } message: {
            Text("\(contact.name) redevient non vérifié, et ses conversations en cours s'effacent.")
        }
    }

    private func update(_ change: IdentityChange) async throws {
        let id = contact.id, text = text
        let isNew = try await vault.change(.none) { try $0.updateContactBundle(id: id, bundle: text, change: change) }
        Haptics.success()
        toasts.show(isNew ? "Nouvelle identité, à vérifier" : "Paquet de clés remplacé", symbol: "shippingbox.fill")
        dismiss()
    }
}

struct RenameContactView: View {
    let contact: ContactSummary
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""

    var body: some View {
        ForgeSheet(title: "Renommer") {
            ForgeSection(title: "Son nom", symbol: "pencil") {
                WellField(title: "Son nom", text: $name, capitalization: .words)
                WorkButton(
                    title: "Enregistrer", symbol: "checkmark",
                    isEnabled: !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ) {
                    let id = contact.id, name = name
                    try await vault.change(.none) { try $0.renameContact(id: id, name: name) }
                    Haptics.success()
                    dismiss()
                }
            }
        }
        .onAppear { name = contact.name }
    }
}

// MARK: - Comparer

/// Les deux empreintes côte à côte : celle que KeyForge a calculée, celle que l'autre lit sur son écran.
struct CompareFingerprintView: View {
    let contact: ContactSummary
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    /// Ce que l'autre lit, tapé ou scanné.
    @State private var read = ""
    @State private var mine: String?
    @State private var isScanning = false
    @State private var problem: String?

    var body: some View {
        ForgeSheet(title: "Comparer l'empreinte") {
            ForgeNote("Appelez \(contact.name), ou retrouvez-vous. N'utilisez pas le canal par lequel le paquet est arrivé\u{A0}: qui l'aurait remplacé remplacerait aussi l'empreinte.")
            FingerprintCheck(
                expected: contact.fingerprint, name: contact.name,
                mismatch: "Si vous avez bien lu, n'envoyez rien à ce contact\u{A0}: demandez-lui un nouveau paquet, en main propre.",
                read: $read, confirm: verify
            ) {
                Button { isScanning = true } label: {
                    Label("Ou scanner son QR code", systemImage: "qrcode.viewfinder").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
                if let problem { ErrorLine(message: problem) }
            }
            if let mine {
                ForgeSection(title: "La vôtre, à lui lire", symbol: "person.wave.2.fill") {
                    FactRow(title: "Empreinte", value: mine, symbol: "touchid", isCode: true)
                    ForgeNote("\(contact.name) la compare de son côté\u{A0}: c'est ce qui prouve que vos messages viennent de vous.")
                }
            }
        }
        .sheet(isPresented: $isScanning) { BundleScanner { take($0) } }
        .task(id: vault.isOpen) {
            guard vault.isOpen else { return }
            mine = try? await vault.read { try $0.currentIdentity()?.fingerprint }
        }
    }

    /// L'empreinte du paquet que l'autre appareil affiche.
    private func take(_ code: String) {
        problem = nil
        Task {
            do {
                read = try await vault.read { try $0.readBundle(text: code).fingerprint }
            } catch {
                problem = error.localizedDescription
            }
        }
    }

    private func verify(_ compared: String) async throws {
        let id = contact.id
        try await vault.change(.none) { try $0.verifyContact(id: id, comparedFingerprint: compared) }
        Haptics.success()
        toasts.show("Empreinte vérifiée", symbol: "checkmark.seal.fill")
        dismiss()
    }
}

/// Une empreinte à comparer, tapée ou à l'œil. `confirm` reçoit celle qui a été comparée, et n'est appelée que si
/// c'est la même.
struct FingerprintCheck<Extra: View>: View {
    let expected: String
    /// Celui qui la lit.
    let name: String
    /// Que faire si elles diffèrent pour de bon.
    let mismatch: String
    /// Ce que l'autre lit, tapé ou scanné.
    @Binding var read: String
    let confirm: @MainActor (String) async throws -> Void
    /// D'autres façons de la recevoir.
    @ViewBuilder let extra: Extra

    private var comparison: FingerprintComparison { FingerprintComparison(expected: expected, read: read) }

    var body: some View {
        ForgeSection(title: "Côte à côte", symbol: "touchid") {
            sideBySide(comparison)
            WellField(title: "Ce que \(name) vous lit", text: $read, capitalization: .characters)
            extra
            if comparison.isDifferent {
                RemarkLine.warning("Les empreintes ne correspondent pas. \(mismatch)")
                ForgeNote("Une faute de frappe\u{202F}? Corrigez-la\u{A0}: seule une empreinte identique se confirme.")
            }
            WorkButton(
                title: "C'est la même", symbol: "checkmark.seal.fill", isEnabled: comparison.isSame
            ) { try await confirm(comparison.read) }
        }
        if !comparison.isDifferent, !comparison.isSame {
            ForgeSection(title: "Déjà comparées à l'œil\u{202F}?", symbol: "eye.fill") {
                ForgeNote("Si \(name) a lu les quatre groupes, et qu'ils sont tous là, à l'identique, inutile de les taper.")
                WorkButton(title: "J'ai comparé les quatre groupes", symbol: "checkmark", isQuiet: true) { try await confirm(expected) }
            }
        }
    }

    private func sideBySide(_ comparison: FingerprintComparison) -> some View {
        VStack(spacing: 10) {
            HStack {
                Text("KeyForge").frame(maxWidth: .infinity)
                Text(name).frame(maxWidth: .infinity)
            }
            .font(.caption.weight(.semibold))
            .foregroundStyle(Color.textSecondary)
            .accessibilityHidden(true)
            ForEach(comparison.blocks) { block in
                HStack {
                    group(block.expected, .gold)
                    Image(systemName: block.verdict.symbol)
                        .foregroundStyle(block.verdict.color)
                        .contentTransition(.symbolEffect(.replace))
                    group(block.read, block.verdict == .different ? .danger : .textPrimary)
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text("Groupe \(block.id + 1)\u{A0}: \(Text(block.expected).speechSpellsOutCharacters())"))
                .accessibilityValue(block.verdict.label)
            }
        }
        .padding(14)
        .background(Color.well, in: RoundedRectangle(cornerRadius: 14))
    }

    private func group(_ text: String, _ color: Color) -> some View {
        Text(text.isEmpty ? "····" : text)
            .font(.system(.title3, design: .monospaced).weight(.bold))
            .lineLimit(1)
            .minimumScaleFactor(0.5)
            .foregroundStyle(text.isEmpty ? Color.textPlaceholder : color)
            .frame(maxWidth: .infinity)
    }
}

private extension FingerprintComparison.Verdict {
    var symbol: String {
        switch self {
        case .missing: "ellipsis"
        case .same: "checkmark.circle.fill"
        case .different: "xmark.octagon.fill"
        }
    }

    var color: Color {
        switch self {
        case .missing: .textSecondary
        case .same: .success
        case .different: .danger
        }
    }

    var label: String {
        switch self {
        case .missing: "À comparer"
        case .same: "Identique"
        case .different: "Différent"
        }
    }
}
