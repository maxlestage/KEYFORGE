import SwiftUI

/// La fiche d'une identité : ce qui se partage, ce qu'elle permet, et sa fin. La clé privée n'est jamais
/// lue ici.
struct IdentityDetailView: View {
    /// Tout ce que montre la fiche : rien de secret.
    private struct Card: Equatable, Sendable {
        var identity: IdentitySummary
        var publicKey: String
        var shareText: String
        /// L'empreinte de la clé d'échange, d'une identité Brocolis.
        var exchangeFingerprint: String?
        var certificate: CertificateDetails?
        /// Celles qui peuvent la remplacer.
        var successors: [IdentitySummary]
        /// Le nom de celle qui l'a remplacée.
        var successor: String?
        /// Celles dont elle a pris la place.
        var predecessors: [IdentitySummary]
        var history: [IdentityEvent]
        /// Ceux avec qui une identité Brocolis garde une conversation.
        var contacts: [ContactSummary] = []

        /// L'avertissement et l'empreinte, sans la clé : elle ne doit plus se retrouver chez personne.
        var notice: String { shareText.components(separatedBy: "\n\n")[0] }
    }

    private enum Sheet: Identifiable {
        case sign, exportKey, rename, expiry, replace, revoke
        var id: Self { self }
    }

    let id: UUID
    /// Montre une autre identité à la place : celle qui la remplace.
    let follow: (UUID) -> Void
    /// La fiche n'a plus d'objet.
    let close: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var card: Card?
    @State private var problem: String?
    @State private var sheet: Sheet?
    /// Celle qui la remplace, à montrer une fois la feuille fermée.
    @State private var next: UUID?
    @State private var isConfirmingRenewal = false
    @State private var isConfirmingDeletion = false

    var body: some View {
        Group {
            if let card {
                page(card)
            } else if let problem {
                ErrorLine(message: problem).padding(20).forgeColumn()
            } else {
                ProgressView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task(id: vault.version) { await load() }
    }

    private func page(_ card: Card) -> some View {
        let identity = card.identity
        return ForgePage {
            header(card).entrance()
            keys(card).forgeCard().entrance(delay: 0.06)
            if identity.mustRenew { renewal }
            if let certificate = card.certificate { details(certificate).entrance(delay: 0.1) }
            uses(identity)
            if !card.contacts.isEmpty { correspondents(card.contacts) }
            history(card)
            management(card)
        }
        .sheet(item: $sheet, onDismiss: {
            guard let next else { return }
            self.next = nil
            follow(next)
        }) { sheet in
            switch sheet {
            case .sign: SignView(identity: identity)
            case .exportKey: ExportPrivateKeyView(identity: identity)
            case .rename: RenameIdentityView(identity: identity)
            case .expiry: IdentityExpiryView(identity: identity)
            case .replace:
                ReplaceIdentityView(identity: identity, successors: card.successors, toWarn: card.contacts.toWarn) { next = $0 }
            case .revoke: RevokeIdentityView(identity: identity, toWarn: card.contacts.toWarn)
            }
        }
        .confirmationDialog(
            "Remplacer «\u{A0}\(identity.name)\u{A0}» par une neuve\u{202F}?", isPresented: $isConfirmingRenewal, titleVisibility: .visible
        ) {
            Button("Créer la nouvelle", role: .destructive) { renew(identity) }
        } message: {
            Text([identity.identityType.renewalWarning, card.contacts.toWarn].compactMap { $0 }.joined(separator: " "))
        }
        .confirmationDialog(
            "Supprimer «\u{A0}\(identity.name)\u{A0}»\u{202F}?", isPresented: $isConfirmingDeletion, titleVisibility: .visible
        ) {
            Button("Supprimer et effacer sa clé privée", role: .destructive) { delete(identity) }
        } message: {
            Text(identity.identityType.deletionWarning)
        }
    }

    // MARK: Ce qu'elle est

    private func header(_ card: Card) -> some View {
        let identity = card.identity, state = identity.state()
        return VStack(spacing: 10) {
            Image(systemName: identity.identityType.symbol)
                .font(.largeTitle.weight(.heavy))
                .foregroundStyle(Color.onAccent)
                .frame(width: 84, height: 84)
                .background(RoundedRectangle(cornerRadius: 24, style: .continuous).fill(Theme.ember))
                .shadow(color: .ember.opacity(0.45), radius: 18)
                .accessibilityHidden(true)
            Text(identity.name)
                .font(.title2.weight(.bold))
                .multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader)
            // Des traits d'union insécables : le nom d'un algorithme ne se coupe pas.
            Text(identity.kindLabel.replacingOccurrences(of: "-", with: "\u{2011}"))
                .accessibilityLabel(identity.kindLabel)
                .multilineTextAlignment(.center)
                .foregroundStyle(Color.textSecondary)
            Label(state.label, systemImage: state.symbol)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(state.color)
            switch state {
            case .inService:
                if let date = identity.expiresAt { note("Expire le \(date.formatted(date: .long, time: .omitted))") }
            case .expired(let date):
                note("Depuis le \(date.formatted(date: .long, time: .omitted)).")
            case .replaced(let date, let successor):
                note("Le \(date.formatted(date: .long, time: .omitted)). Ne partagez plus cette clé.")
                if let name = card.successor {
                    Button {
                        follow(successor)
                    } label: {
                        Label("Voir la nouvelle\u{A0}: \(name)", systemImage: "arrow.forward.circle").wideLabel()
                    }
                    .buttonStyle(.bordered)
                    .tint(.ember)
                }
            case .revoked(let date, let reason):
                note("Le \(date.formatted(date: .long, time: .omitted))\u{A0}: \(reason)")
            }
        }
        .frame(maxWidth: .infinity)
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .font(.footnote)
            .multilineTextAlignment(.center)
            .foregroundStyle(Color.textSecondary)
    }

    private func keys(_ card: Card) -> some View {
        let identity = card.identity, isBundle = identity.identityType == .brocolis, isInService = identity.state() == .inService
        return VStack(spacing: 16) {
            // Un certificat entier ne tient pas dans un QR code.
            if isInService, identity.identityType != .certificate {
                QRCodeCard(text: card.publicKey, title: isBundle ? "Paquet de clés" : "Clé publique")
            }
            FactRow(title: "Empreinte", value: identity.fingerprint, symbol: "touchid", isCode: true)
            if let exchange = card.exchangeFingerprint {
                FactRow(title: "Clé d'échange", value: exchange, symbol: "key.horizontal.fill", isCode: true)
            }
            if isInService {
                PublicTextBlock(text: card.publicKey, name: isBundle ? "Paquet de clés" : "Clé publique")
                AdaptiveRow {
                    ShareLink(item: isBundle ? card.publicKey : card.shareText) {
                        Label("Partager", systemImage: "square.and.arrow.up").wideLabel()
                    }
                    .buttonStyle(.bordered)
                    .tint(.ember)
                    CopyPublicButton(text: card.publicKey, done: isBundle ? "Paquet de clés copié" : "Clé publique copiée")
                }
                ForgeNote(identity.identityType.sharingNote)
            } else {
                formerKeys(card)
            }
        }
    }

    /// Hors service : ni paquet, ni QR code. De quoi le dire à ceux qui l'ont, et la clé publique tant qu'elle
    /// sert encore à quelque chose, avec son avertissement.
    @ViewBuilder
    private func formerKeys(_ card: Card) -> some View {
        let identity = card.identity, isPersonal = [.brocolis, .signing].contains(identity.identityType)
        RemarkLine.warning(identity.outOfServiceNote)
        if !identity.isActive, isPersonal {
            ShareLink(item: card.notice) {
                Label("Prévenir mes contacts", systemImage: "megaphone.fill").wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.ember)
            if let names = card.contacts.toWarn { ForgeNote(names) }
        }
        if let use = identity.identityType.formerKeyUse {
            CopyPublicButton(text: card.shareText, title: "Copier la clé publique", done: "Clé publique copiée")
            ForgeNote(use)
        }
    }

    /// Une identité expirée : lui rendre du temps, ou en changer.
    private var renewal: some View {
        ForgeSection(title: "Elle a expiré", symbol: "calendar.badge.exclamationmark") {
            ActionRow(
                title: "Changer l'échéance", symbol: "calendar.badge.clock", detail: "Ses clés et son empreinte ne changent pas."
            ) { sheet = .expiry }
            ActionRow(
                title: "Remplacer par une neuve", symbol: "arrow.triangle.2.circlepath",
                detail: "Même nom, même type, clés neuves, sans échéance."
            ) { isConfirmingRenewal = true }
        }
    }

    private func details(_ certificate: CertificateDetails) -> some View {
        ForgeSection(title: "Le certificat", symbol: "checkmark.seal.fill") {
            FactRow(title: "Sujet", value: certificate.subject, symbol: "person.text.rectangle.fill")
            FactRow(title: "Émetteur", value: certificate.issuer, symbol: "building.columns.fill")
            if !certificate.alternativeNames.isEmpty {
                FactRow(title: "Noms", value: certificate.alternativeNames.joined(separator: "\n"), symbol: "globe")
            }
            FactRow(
                title: "Valable du", value: certificate.notBefore.formatted(date: .long, time: .omitted), symbol: "calendar"
            )
            FactRow(title: "Au", value: certificate.notAfter.formatted(date: .long, time: .omitted), symbol: "calendar.badge.clock")
            FactRow(title: "Clé", value: certificate.key, symbol: "key.fill")
            FactRow(title: "Signature", value: certificate.signature, symbol: "signature")
            if certificate.isWeak {
                RemarkLine.warning("Trop faible\u{A0}: sa clé RSA a moins de 2\u{202F}048 bits, ou sa signature est en MD5, en SHA-1 ou fausse. Il peut être contrefait. Demandez-en un autre.")
            }
            if certificate.isAuthority {
                FactRow(title: "Usage", value: "Autorité\u{A0}: il peut en signer d'autres", symbol: "building.columns")
            }
            FactRow(title: "Signé par lui-même", value: certificate.selfSigned.label, symbol: "signature")
            FactRow(title: "Numéro de série", value: certificate.serial, symbol: "number", isCode: true)
            FactRow(title: "SHA-1", value: certificate.sha1, symbol: "touchid", isCode: true)
            ForgeNote("KeyForge lit ce que dit le certificat, sans vérifier l'autorité qui l'a émis. L'empreinte SHA-1 ne sert qu'à comparer avec d'anciens outils.")
        }
    }

    // MARK: Ce qu'elle permet

    @ViewBuilder
    private func uses(_ identity: IdentitySummary) -> some View {
        let canSign = identity.identityType == .signing && identity.state() == .inService && identity.hasPrivateKey
        let isSender = identity.identityType == .brocolis && identity.isActive
        if canSign || isSender || identity.canExportPrivateKey {
            VStack(alignment: .leading, spacing: 12) {
                if canSign {
                    ActionRow(
                        title: "Signer un texte ou un fichier", symbol: "signature",
                        detail: "Chacun pourra vérifier qu'il vient de vous, et qu'il n'a pas changé."
                    ) { sheet = .sign }
                }
                if isSender {
                    ActionRow(
                        title: "Renouveler le paquet de clés", symbol: "arrow.clockwise",
                        detail: "KeyForge le fait chaque semaine. L'empreinte ne change pas, et les paquets récents se lisent encore."
                    ) {
                        toasts.perform("Paquet de clés renouvelé") { try await vault.change(.none) { try $0.rotatePrekeys(id: identity.id) } }
                    }
                }
                if identity.canExportPrivateKey {
                    ActionRow(
                        title: "Exporter la clé privée de «\u{A0}\(identity.name)\u{A0}»", symbol: "key.fill",
                        detail: "Qui l'obtient peut se faire passer pour vous."
                    ) { sheet = .exportKey }
                }
            }
            .forgeCard()
        }
        if identity.identityType == .brocolis {
            ForgeNote("Sa clé privée ne s'exporte pas\u{A0}: deux copies du même appareil se liraient l'une l'autre. Elle ne voyage que dans une sauvegarde complète.")
        } else if !identity.hasPrivateKey {
            ForgeNote("KeyForge n'a que la partie publique de ce certificat.")
        }
    }

    // MARK: Son histoire

    private func correspondents(_ contacts: [ContactSummary]) -> some View {
        ForgeSection(title: "Contacts", symbol: "person.2.fill") {
            ForEach(contacts) { contact in
                FactRow(title: contact.name, value: contact.status.label, symbol: "person.fill")
            }
            ForgeNote("Ceux avec qui cette identité garde une conversation. D'autres ont pu recevoir son paquet\u{A0}: un message autonome ne laisse pas de conversation, et les vieilles s'effacent.")
        }
    }

    private func history(_ card: Card) -> some View {
        ForgeSection(title: "Historique", symbol: "clock.arrow.circlepath") {
            ForEach(Array(card.history.enumerated()), id: \.offset) { _, event in
                let day = event.at.formatted(date: .abbreviated, time: .omitted)
                FactRow(
                    title: event.label, value: event.count > 1 ? "\(event.count) fois, le \(day)" : day, symbol: event.symbol
                )
            }
            ForEach(card.predecessors) { former in
                ActionRow(title: "Voir l'ancienne\u{A0}: \(former.name)", symbol: "arrow.backward.circle") { follow(former.id) }
            }
        }
    }

    // MARK: Sa fin

    private func management(_ card: Card) -> some View {
        let identity = card.identity
        return ForgeSection(title: "Gérer", symbol: "arrow.triangle.2.circlepath") {
            ActionRow(
                title: "Renommer", symbol: "pencil", detail: "Ses clés et son empreinte ne changent pas."
            ) { sheet = .rename }
            // Expirée, sa carte « Elle a expiré » propose déjà les deux.
            if identity.canRenew, !identity.mustRenew {
                ActionRow(
                    title: "Changer l'échéance", symbol: "calendar.badge.clock",
                    detail: identity.expiresAt.map { "Le \($0.formatted(date: .long, time: .omitted))" } ?? "Elle n'en a pas."
                ) { sheet = .expiry }
                ActionRow(
                    title: "Remplacer par une neuve", symbol: "arrow.triangle.2.circlepath",
                    detail: "Même nom, même type, clés neuves."
                ) { isConfirmingRenewal = true }
            }
            if !card.successors.isEmpty {
                ActionRow(
                    title: "Remplacer par une autre", symbol: "arrow.left.arrow.right",
                    detail: "Une identité déjà dans KeyForge prend sa place."
                ) { sheet = .replace }
            } else if identity.identityType == .certificate, identity.isActive {
                ForgeNote("Pour le remplacer, importez d'abord le nouveau certificat\u{A0}: il sera proposé ici.")
            }
            if identity.isActive || identity.state().isReplaced {
                ActionRow(
                    title: "Révoquer", symbol: "nosign", detail: "Pour toujours\u{A0}: elle ne doit plus servir.",
                    isDestructive: true
                ) { sheet = .revoke }
            }
            ActionRow(
                title: "Supprimer", symbol: "trash", detail: "L'efface de KeyForge, avec sa clé privée.",
                isDestructive: true
            ) { isConfirmingDeletion = true }
        }
    }

    // MARK: Faire

    private func load() async {
        guard vault.isOpen else { return }
        let id = id
        do {
            let found = try await vault.read { session in
                let identity = try session.identity(id: id), all = try session.identities()
                let publicKey = try session.identityPublicKey(id: id)
                var card = Card(
                    identity: identity, publicKey: publicKey, shareText: try session.identityShareText(id: id),
                    successors: identity.successors(in: all), predecessors: identity.predecessors(in: all),
                    history: identity.history(try session.journal(filter: JournalFilter(subject: id, limit: 200)))
                )
                if identity.identityType == .brocolis {
                    card.contacts = try session.correspondents(of: id)
                    card.exchangeFingerprint = try session.readBundle(text: publicKey).exchangeFingerprint
                }
                if identity.identityType == .certificate { card.certificate = try session.identityCertificate(id: id) }
                if case .rotated(_, let by) = identity.status { card.successor = all.first { $0.id == by }?.name }
                return card
            }
            guard !Task.isCancelled else { return }
            withAnimation(card == nil ? nil : .snappy) { (card, problem) = (found, nil) }
        } catch let error as KeyForgeError where error.code == .notFound && card != nil {
            // Elle vient d'être supprimée : la fiche se ferme.
        } catch {
            if vault.isOpen, !Task.isCancelled { (card, problem) = (nil, error.localizedDescription) }
        }
    }

    private func renew(_ identity: IdentitySummary) {
        Task {
            guard await vault.authorize(.delete, reason: "Remplacez «\u{A0}\(identity.name)\u{A0}»") else { return }
            toasts.perform("Nouvelle identité créée", symbol: identity.identityType.symbol) {
                follow(try await vault.change(.none) { try $0.renewIdentity(id: identity.id) })
            }
        }
    }

    private func delete(_ identity: IdentitySummary) {
        Task {
            guard await vault.authorize(.delete, reason: "Supprimez «\u{A0}\(identity.name)\u{A0}»") else { return }
            toasts.perform("Identité supprimée", symbol: "trash.fill") {
                try await vault.change(.none) { try $0.deleteIdentity(id: identity.id) }
                close()
            }
        }
    }
}

private extension IdentitySummary {
    /// Vrai si elle a expiré et peut reprendre du service.
    var mustRenew: Bool {
        if case .expired = state() { canRenew } else { false }
    }
}

private extension IdentityState {
    var isReplaced: Bool {
        if case .replaced = self { true } else { false }
    }
}

private extension IdentityType {
    /// À qui donner la partie publique.
    var sharingNote: String {
        switch self {
        case .brocolis: "Rien de secret ici. Donnez ce paquet à qui veut vous écrire, puis comparez l'empreinte de vive voix."
        case .ssh: "Rien de secret ici. Ajoutez cette ligne au fichier ~/.ssh/authorized_keys du serveur, ou à votre compte GitHub ou GitLab."
        case .signing: "Rien de secret ici. Donnez cette clé, ou son empreinte, à qui doit vérifier vos signatures."
        case .certificate: "Rien de secret ici\u{A0}: c'est le certificat que vos serveurs présentent."
        }
    }

    var renewalWarning: String {
        switch self {
        case .brocolis: "Vos contacts devront recevoir votre nouveau paquet et comparer la nouvelle empreinte. Les messages déjà envoyés à l'ancienne identité s'ouvriront encore."
        case .ssh: "Installez la nouvelle clé publique sur vos serveurs avant d'y retirer l'ancienne, qui reste ici."
        case .signing: "Donnez la nouvelle empreinte à qui vérifie vos signatures. Celles déjà faites restent justes."
        case .certificate: ""
        }
    }

    var deletionWarning: String {
        switch self {
        case .brocolis: "Les messages qui lui sont destinés ne pourront plus s'ouvrir, et ses conversations s'effacent. Seule une sauvegarde la ramènerait."
        case .ssh: "Vous ne pourrez plus vous connecter avec cette clé. Seule une sauvegarde la ramènerait."
        case .signing: "Vous ne pourrez plus signer avec cette clé. Seule une sauvegarde la ramènerait."
        case .certificate: "Le certificat et sa clé privée s'effacent. Seule une sauvegarde les ramènerait."
        }
    }
}
