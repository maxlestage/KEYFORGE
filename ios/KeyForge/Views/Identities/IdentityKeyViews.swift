import SwiftUI

// Se servir d'une clé : l'exporter, signer, vérifier.

/// La clé privée d'une identité, à enregistrer hors de KeyForge.
struct ExportPrivateKeyView: View {
    let identity: IdentitySummary
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings
    @Environment(ToastCenter.self) private var toasts
    @State private var isProtected = true
    @State private var phrase: SecretString = ""
    @State private var again: SecretString = ""
    /// Le fichier exporté. La clé n'est que là, et part avec cet écran.
    @State private var file: URL?
    @State private var presence = ScreenPresence()

    private var isSsh: Bool { identity.identityType == .ssh }
    private var usesPhrase: Bool { isSsh && isProtected }

    var body: some View {
        ForgeSheet(title: "Clé privée", close: "Fermer") {
            if let file { exported(file) } else { form }
        }
        .tracksPresence(presence)
        .onDisappear { WorkFolder.remove(file) }
    }

    private var form: some View {
        ForgeSection(title: "«\u{A0}\(identity.name)\u{A0}» hors de KeyForge", symbol: "key.fill") {
            RemarkLine.warning(risk)
            if isSsh {
                Toggle(isOn: $isProtected.animation(.snappy)) {
                    Text("La protéger par une phrase").font(.subheadline)
                }
                .tint(.ember)
                if isProtected {
                    SecretInput(title: "Phrase de la clé", text: $phrase.value).inWell()
                    SecretInput(title: "La même, encore", text: $again.value).inWell()
                    if !again.isEmpty, again != phrase {
                        ForgeNote("Les deux phrases sont différentes.")
                    }
                    ForgeNote("ssh la demandera à chaque emploi. KeyForge ne la garde pas.")
                } else {
                    RemarkLine.warning("Sans phrase, le fichier suffit à se connecter à votre place.")
                }
            } else {
                ForgeNote(identity.identityType == .signing
                    ? "La graine Ed25519, en hexadécimal, en clair."
                    : "La clé telle que vous l'avez importée, en clair.")
            }
            WorkButton(
                title: "Exporter la clé privée de «\u{A0}\(identity.name)\u{A0}»", symbol: "square.and.arrow.up",
                isEnabled: !usesPhrase || !phrase.isEmpty && phrase == again
            ) { try await export() }
        }
    }

    private func exported(_ file: URL) -> some View {
        ForgeSection(title: "Clé privée prête", symbol: "checkmark.seal.fill") {
            Text(file.lastPathComponent)
                .font(.system(.footnote, design: .monospaced))
                .foregroundStyle(Color.textSecondary)
            ShareFileButton(file: file)
            Button {
                copy(file)
            } label: {
                Label("Copier", systemImage: "doc.on.doc").wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.ember)
            ForgeNote("KeyForge efface sa copie dès que vous fermez cet écran.")
            if isSsh { ForgeNote("Sur votre ordinateur, rangez-la dans ~/.ssh, puis chmod 600.") }
        }
    }

    private var risk: String {
        switch identity.identityType {
        case .ssh: "Qui a cette clé se connecte à vos serveurs. Ne l'envoyez jamais par courriel ni par messagerie."
        case .signing, .brocolis: "Qui a cette clé signe à votre place. Ne l'envoyez jamais par courriel ni par messagerie."
        case .certificate: "Qui a cette clé se fait passer pour le titulaire du certificat."
        }
    }

    private func export() async throws {
        guard await vault.authorize(.export, reason: "Exportez la clé privée de «\u{A0}\(identity.name)\u{A0}»") else { return }
        let id = identity.id, name = identity.privateKeyFileName, phrase = usesPhrase ? phrase : nil
        let written = try await vault.change(.none) { session in
            let key = try session.exportIdentityPrivateKey(id: id, passphrase: phrase)
            let file = try WorkFolder.make().appendingPathComponent(name)
            do {
                try Data(key.value.utf8).write(to: file, options: .completeFileProtection)
            } catch {
                WorkFolder.remove(file)
                throw error
            }
            return file
        }
        // Fermé ou verrouillé pendant l'écriture : plus personne n'effacerait ce fichier.
        guard !presence.isGone, vault.isOpen else {
            WorkFolder.remove(written)
            throw KeyForgeError.locked
        }
        (self.phrase, again) = ("", "")
        Haptics.success()
        withAnimation(.spring) { file = written }
    }

    private func copy(_ file: URL) {
        Task {
            guard await vault.authorize(.copy, reason: "Copiez cette clé privée") else { return }
            do {
                Clipboard.copy(SecretString(try await Picked.text(file)), policy: settings.policy)
                Haptics.success()
                toasts.show("Copiée · effacée dans \(durationLabel(settings.policy.clipboardClear))", symbol: "doc.on.doc.fill")
            } catch {
                toasts.show(error)
            }
        }
    }
}

// MARK: - Signer et vérifier

/// Le bouton qui choisit un fichier, puis son nom et sa taille. Le fichier reste où il est.
struct FilePickButton: View {
    @Binding var file: PickedFile?
    @State private var size: Int64?
    @State private var isPicking = false
    @State private var isWaiting = false
    @State private var problem: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let file {
                Label(
                    size.map { "\(file.name) · \($0.formatted(.byteCount(style: .file)))" } ?? file.name, systemImage: "doc.fill"
                )
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Color.textPrimary)
            }
            if let problem { ErrorLine(message: problem) }
            Button {
                isPicking = true
            } label: {
                if isWaiting {
                    ProgressView().wideLabel().accessibilityLabel("Lecture du fichier")
                } else {
                    Label(file == nil ? "Choisir un fichier" : "En choisir un autre", systemImage: "folder").wideLabel()
                }
            }
            .buttonStyle(.bordered)
            .tint(.ember)
            .disabled(isWaiting)
        }
        .fileImporter(isPresented: $isPicking, allowedContentTypes: [.item]) { result in
            switch result {
            case .success(let url): take(PickedFile(url: url))
            case .failure(let error): problem = error.localizedDescription
            }
        }
    }

    /// Le fichier n'est pris qu'une fois sur cet appareil.
    private func take(_ picked: PickedFile) {
        (file, size, problem, isWaiting) = (nil, nil, nil, true)
        Task {
            defer { isWaiting = false }
            do {
                let found = try await Task.detached {
                    try picked.download()
                    return picked.access { try? $0.resourceValues(forKeys: [.fileSizeKey]).fileSize }
                }.value
                (file, size) = (picked, found.map(Int64.init))
            } catch {
                problem = error.localizedDescription
            }
        }
    }
}

private enum Signed: Hashable {
    case text, file

    static let choices: [(value: Signed, label: String)] = [(.text, "Un texte"), (.file, "Un fichier")]
}

/// Signe un texte ou un fichier avec une clé de signature.
struct SignView: View {
    let identity: IdentitySummary
    @Environment(VaultStore.self) private var vault
    @State private var subject = Signed.text
    @State private var text = ""
    @State private var file: PickedFile?
    @State private var signature: String?

    var body: some View {
        ForgeSheet(title: "Signer avec «\u{A0}\(identity.name)\u{A0}»", close: "Fermer") {
            ForgeSection(title: "À signer", symbol: "signature") {
                KindPicker(title: "À signer", choices: Signed.choices, selection: $subject)
                switch subject {
                case .text:
                    TokenEditor(text: $text, placeholder: "Le texte, exactement comme vous l'enverrez")
                case .file:
                    FilePickButton(file: $file)
                }
                WorkButton(
                    title: "Signer", symbol: "signature", isEnabled: subject == .text ? !text.isEmpty : file != nil
                ) { try await sign() }
            }
            if let signature {
                ForgeSection(title: "La signature", symbol: "checkmark.seal.fill") {
                    PublicTextBlock(text: signature, name: "Signature")
                    AdaptiveRow {
                        ShareLink(item: signature) {
                            Label("Partager", systemImage: "square.and.arrow.up").wideLabel()
                        }
                        .buttonStyle(.bordered)
                        .tint(.ember)
                        CopyPublicButton(text: signature, done: "Signature copiée")
                    }
                    ForgeNote("Joignez-la \(subject == .text ? "au texte, sans rien y changer, pas même une espace" : "au fichier"). Pour la vérifier, il faut votre empreinte\u{A0}: \(identity.fingerprint).")
                }
                .transition(.opacity)
            }
        }
        // La signature d'un autre contenu n'est plus la bonne.
        .onChange(of: text) { signature = nil }
        .onChange(of: file?.url) { signature = nil }
        .onChange(of: subject) { signature = nil }
    }

    private func sign() async throws {
        let id = identity.id, text = text, file = subject == .file ? file : nil
        let made = try await vault.keepingOpen {
            try await vault.read { session in
                if let file { try file.access { try session.signFile(id: id, file: $0) } } else { try session.signText(id: id, text: text) }
            }
        }
        Haptics.success()
        withAnimation(.spring) { signature = made }
    }
}

/// Garde la clé d'une signature juste pour un contact, une fois son empreinte comparée avec lui : ses prochaines
/// signatures porteront son nom. Son paquet de clés n'y est pour rien, vérifié ou non.
struct KeepSigningKeyView: View {
    let signature: VerifiedSignature
    let onKept: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    /// `nil` : pas encore lus.
    @State private var contacts: [ContactSummary]?
    @State private var chosen: UUID?
    @State private var read = ""

    private var contact: ContactSummary? { contacts?.first { $0.id == chosen } }

    var body: some View {
        ForgeSheet(title: "Garder cette clé") {
            ForgeSection(title: "De qui est-elle\u{202F}?", symbol: "person.fill") {
                if let contacts, contacts.isEmpty {
                    ForgeNote("Vous n'avez aucun contact. Ajoutez d'abord le signataire dans Partage, avec son paquet de clés.")
                } else if let contacts {
                    CardPicker(title: "Contact", selection: $chosen) {
                        Text("À choisir").tag(UUID?.none)
                        ForEach(contacts) { Text($0.name).tag(Optional($0.id)) }
                    }
                }
                if let old = contact?.signingFingerprint {
                    RemarkLine.warning("Ce contact a déjà une clé de signature. Celle-ci la remplacera.")
                    FactRow(title: "L'ancienne", value: old, symbol: "touchid", isCode: true)
                }
            }
            if let contact {
                ForgeNote("Appelez \(contact.name), ou retrouvez-vous\u{A0}: l'empreinte se lit sur la page de son identité de signature. N'utilisez pas le canal par lequel la signature est arrivée.")
                FingerprintCheck(
                    expected: signature.fingerprint, name: contact.name,
                    mismatch: "Si vous avez bien lu, cette signature n'est pas de \(contact.name).", read: $read,
                    confirm: { try await keep($0, for: contact) }
                ) {}
            }
        }
        .onChange(of: chosen) { read = "" }
        .task(id: vault.version) {
            guard vault.isOpen, let known = try? await vault.read({ try $0.contacts() }) else { return }
            contacts = known.filter { $0.status != .revoked }
        }
    }

    private func keep(_ compared: String, for contact: ContactSummary) async throws {
        let (id, key) = (contact.id, signature.publicKey)
        try await vault.change(.none) { try $0.setContactSigningKey(id: id, publicKey: key, comparedFingerprint: compared) }
        Haptics.success()
        toasts.show("Clé gardée pour \(contact.name)", symbol: "person.badge.key.fill")
        dismiss()
        onKept()
    }
}

/// Vérifie la signature d'un texte ou d'un fichier reçu.
struct VerifySignatureView: View {
    private struct Verdict: Equatable {
        var signature: VerifiedSignature
        /// Comparée à la clé que l'on attendait, si on l'a donnée.
        var isExpected: Bool?
    }

    @Environment(VaultStore.self) private var vault
    @State private var subject = Signed.text
    @State private var text = ""
    @State private var file: PickedFile?
    @State private var signature = ""
    @State private var publicKey = ""
    @State private var verdict: Verdict?
    @State private var isKeeping = false

    var body: some View {
        ForgeSheet(title: "Vérifier une signature", close: "Fermer") {
            ForgeSection(title: "Ce qui a été signé", symbol: "doc.text.fill") {
                KindPicker(title: "Ce qui a été signé", choices: Signed.choices, selection: $subject)
                switch subject {
                case .text: TokenEditor(text: $text, placeholder: "Le texte reçu, sans rien y changer")
                case .file: FilePickButton(file: $file)
                }
            }
            ForgeSection(title: "La signature", symbol: "signature") {
                TokenEditor(text: $signature, placeholder: "[[KEYFORGE-SIG:v1:…]]", minHeight: 80)
                Text("La clé publique attendue, si vous l'avez")
                    .font(.subheadline.weight(.semibold))
                TokenEditor(text: $publicKey, placeholder: "[[KEYFORGE-PUB:v1:…]]", minHeight: 60)
                WorkButton(
                    title: "Vérifier", symbol: "checkmark.seal",
                    isEnabled: !signature.isEmpty && (subject == .text ? !text.isEmpty : file != nil)
                ) { try await verify() }
            }
            if let verdict { result(verdict).transition(.opacity) }
        }
        .onChange(of: text) { verdict = nil }
        .onChange(of: file?.url) { verdict = nil }
        .onChange(of: subject) { verdict = nil }
        .onChange(of: signature) { verdict = nil }
        .onChange(of: publicKey) { verdict = nil }
        .sheet(isPresented: $isKeeping) {
            if let signature = verdict?.signature {
                // Vérifiée de nouveau, la signature porte maintenant son nom.
                KeepSigningKeyView(signature: signature) { Task { try? await verify() } }
            }
        }
    }

    private func result(_ verdict: Verdict) -> some View {
        let signer = verdict.signature.identity, contact = verdict.signature.contact
        return ForgeSection(
            title: verdict.isExpected == false ? "Signé par une autre clé" : "Signature juste",
            symbol: verdict.isExpected == false ? "exclamationmark.triangle.fill" : "checkmark.seal.fill"
        ) {
            ForgeNote("\(subject == .text ? "Ce texte" : "Ce fichier") n'a pas changé depuis sa signature.")
            FactRow(title: "Empreinte du signataire", value: verdict.signature.fingerprint, symbol: "touchid", isCode: true)
            if let signer {
                FactRow(title: "Dans KeyForge", value: "\(signer.name) (\(signer.state().label.lowercased()))", symbol: "signature")
                if signer.state() != .inService {
                    RemarkLine.warning("Rien ne dit si cette signature date d'avant ou d'après.")
                }
            }
            if let contact {
                FactRow(title: "Signé par", value: contact.name, symbol: "person.fill")
                if contact.status == .revoked {
                    RemarkLine.warning("Vous avez révoqué ce contact\u{A0}: ne vous fiez pas à ce qu'il signe.", symbol: "nosign")
                }
            }
            switch verdict.isExpected {
            case true?: RemarkLine("C'est bien la clé attendue.", symbol: "checkmark.circle.fill", color: .success)
            case false?: RemarkLine.warning("Ce n'est pas la clé attendue\u{A0}: ne vous y fiez pas.")
            case nil:
                if contact != nil {
                    RemarkLine("C'est la clé que vous avez comparée avec ce contact.", symbol: "checkmark.circle.fill", color: .success)
                } else if signer == nil {
                    RemarkLine.warning("KeyForge ne connaît pas cette clé. Comparez l'empreinte à celle que le signataire vous a donnée par un autre moyen.")
                }
            }
            if signer == nil, contact == nil, verdict.isExpected != false {
                Button { isKeeping = true } label: {
                    Label("Garder cette clé pour un contact", systemImage: "person.badge.key.fill").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
            }
        }
    }

    private func verify() async throws {
        let text = text, signature = signature, file = subject == .file ? file : nil
        let expected = publicKey.trimmingCharacters(in: .whitespacesAndNewlines)
        let found = try await vault.keepingOpen {
            try await vault.read { session in
                let own = expected.isEmpty ? nil : try signingKeyFingerprint(publicKey: expected)
                let verified = if let file {
                    try file.access { try session.verifyFile(file: $0, signature: signature) }
                } else {
                    try session.verifyText(text: text, signature: signature)
                }
                return Verdict(signature: verified, isExpected: own.map { $0 == verified.fingerprint })
            }
        }
        Haptics.success()
        withAnimation(.spring) { verdict = found }
    }
}
