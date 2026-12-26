import SwiftUI

// Créer, importer, remplacer, révoquer une identité.

/// Une identité neuve, forgée sur l'appareil.
struct CreateIdentityView: View {
    let onCreated: (UUID) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss
    @State private var kind: NewIdentityKind
    @State private var name = ""
    @State private var expiry: Date?
    /// Une identité Brocolis est déjà en service.
    @State private var hasBrocolis = false

    /// `kind` : ce qui est proposé d'abord.
    init(kind: NewIdentityKind = .ssh(.ed25519), onCreated: @escaping (UUID) -> Void) {
        self.onCreated = onCreated
        _kind = State(initialValue: kind)
    }

    var body: some View {
        ForgeSheet(title: "Nouvelle identité") {
            ForgeSection(title: "Pour quoi faire\u{202F}?", symbol: "sparkles") {
                ForEach(NewIdentityKind.all, id: \.self) { choice in
                    Button {
                        Haptics.selection()
                        withAnimation(.snappy) { kind = choice }
                    } label: {
                        HStack(spacing: 14) {
                            Image(systemName: kind == choice ? "largecircle.fill.circle" : "circle")
                                .foregroundStyle(kind == choice ? Color.ember : Color.outline)
                                .accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 3) {
                                Text(choice.label).font(.subheadline.weight(.semibold)).foregroundStyle(Color.textPrimary)
                                Text(choice.use).font(.footnote).foregroundStyle(Color.textSecondary)
                            }
                            .multilineTextAlignment(.leading)
                            Spacer(minLength: 0)
                        }
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(kind == choice ? .isSelected : [])
                }
                if kind == .brocolis, hasBrocolis {
                    RemarkLine.warning("Vous avez déjà une identité Brocolis en service. Celle-ci aura son propre paquet et sa propre empreinte\u{202F}; il faudra choisir laquelle envoie.")
                }
            }
            ForgeSection(title: "Son échéance", symbol: "calendar.badge.clock") {
                IdentityExpiryFields(type: kind.type, expiry: $expiry)
            }
            ForgeSection(title: "Son nom", symbol: "tag.fill") {
                WellField(title: kind.suggestedName, text: $name)
                ForgeNote(kind.type == .ssh
                    ? "Il suit la clé publique, en commentaire\u{A0}: vos serveurs le verront."
                    : "Il aide à la reconnaître, et figure dans le texte que vous partagez.")
                WorkButton(title: "Créer", symbol: "hammer.fill") {
                    let (kind, expiry) = (kind, expiry), typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
                    let id = try await vault.change(.none) {
                        try $0.createIdentity(name: typed.isEmpty ? kind.suggestedName : typed, kind: kind, expiresAt: expiry)
                    }
                    dismiss()
                    onCreated(id)
                }
            }
        }
        .task(id: vault.version) {
            if vault.isOpen { hasBrocolis = (try? await vault.read { try $0.currentIdentity() }) != nil }
        }
    }
}

/// L'échéance d'une identité, dans une carte : aucune, ou une date, et ce qu'elle change.
private struct IdentityExpiryFields: View {
    let type: IdentityType
    @Binding var expiry: Date?

    var body: some View {
        OptionToggle(
            title: "Elle expire", detail: "Facultatif. Sans échéance, elle sert tant que vous la gardez.",
            isOn: Binding(get: { expiry != nil }, set: { expiry = $0 ? ExpiryChoice.nextYear : nil })
        )
        if let date = expiry {
            ExpiryPicker(date: Binding(get: { date }, set: { expiry = $0 }))
            ForgeNote(type.expiryConsequence)
        }
    }
}

/// Une autre échéance pour une identité, ou aucune. Expirée, elle reprend du service.
struct IdentityExpiryView: View {
    let identity: IdentitySummary
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var expiry: Date?

    init(identity: IdentitySummary) {
        self.identity = identity
        _expiry = State(initialValue: identity.state() == .inService
            ? identity.expiresAt.map { max($0, ExpiryChoice.earliest) } : ExpiryChoice.nextYear)
    }

    var body: some View {
        ForgeSheet(title: "Échéance") {
            ForgeSection(title: identity.name, symbol: "calendar.badge.clock") {
                IdentityExpiryFields(type: identity.identityType, expiry: $expiry)
                WorkButton(title: "Enregistrer", symbol: "checkmark", isEnabled: expiry != identity.expiresAt) {
                    let (id, date) = (identity.id, expiry)
                    try await vault.change(.none) { try $0.setIdentityExpiry(id: id, expiresAt: date) }
                    Haptics.success()
                    toasts.show(date == nil ? "Échéance retirée" : "Échéance enregistrée", symbol: "calendar.badge.clock")
                    dismiss()
                }
            }
        }
    }
}

/// Un autre nom pour une identité. Ni ses clés, ni son empreinte ne changent.
struct RenameIdentityView: View {
    let identity: IdentitySummary
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var name: String

    init(identity: IdentitySummary) {
        self.identity = identity
        _name = State(initialValue: identity.name)
    }

    private var typed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        ForgeSheet(title: "Renommer") {
            ForgeSection(title: "Son nom", symbol: "tag.fill") {
                WellField(title: "Son nom", text: $name)
                ForgeNote(identity.identityType == .ssh
                    ? "Il suit la clé publique, en commentaire. Là où elle est déjà installée, l'ancien nom reste, et elle sert comme avant."
                    : "Vos contacts gardent le nom qu'ils vous ont donné, et ce que vous avez déjà partagé ne change pas.")
                WorkButton(
                    title: "Enregistrer", symbol: "checkmark", isEnabled: !typed.isEmpty && typed != identity.name
                ) {
                    let id = identity.id, name = typed
                    try await vault.change(.none) { try $0.renameIdentity(id: id, name: name) }
                    Haptics.success()
                    toasts.show("Identité renommée", symbol: "pencil")
                    dismiss()
                }
            }
        }
    }
}

/// D'où vient une clé ou un certificat : le presse-papiers, ou un fichier.
private struct PasteOrFile: View {
    let paste: () -> Void
    let pick: () -> Void

    var body: some View {
        AdaptiveRow {
            Button(action: paste) { Label("Coller", systemImage: "doc.on.clipboard").wideLabel() }
            Button(action: pick) { Label("Choisir un fichier", systemImage: "folder").wideLabel() }
        }
        .buttonStyle(.bordered)
        .tint(.ember)
    }
}

/// Une clé de signature exportée par KeyForge, collée ou lue dans son fichier.
struct ImportSigningKeyView: View {
    let onImported: (UUID) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss
    @State private var key: SecretString = ""
    @State private var name = ""
    @State private var problem: String?
    @State private var isPicking = false

    var body: some View {
        ForgeSheet(title: "Importer une clé") {
            ForgeSection(title: "La clé de signature", symbol: "signature") {
                ForgeNote("Celle que KeyForge a exportée\u{A0}: 64 chiffres et lettres, dans un fichier en .ed25519.txt.")
                PasteOrFile { take { try Picked.pasted() } } pick: { isPicking = true }
                if let problem { ErrorLine(message: problem) }
                if !key.isEmpty {
                    RemarkLine("Clé prête à importer", symbol: "checkmark.circle.fill", color: .success)
                    WellField(title: "Son nom", text: $name)
                    WorkButton(title: "Importer", symbol: "tray.and.arrow.down.fill") { try await importKey() }
                    ForgeNote("Même clé, même empreinte\u{A0}: ceux qui vérifient vos signatures n'ont rien à changer. Effacez ensuite le fichier.")
                }
            }
        }
        .fileImporter(isPresented: $isPicking, allowedContentTypes: [.item]) { result in
            // L'échec se dit comme celui d'une lecture.
            take { try await Picked.text(result.get()) }
        }
    }

    private func take(_ read: @escaping @MainActor () async throws -> String) {
        (key, problem) = ("", nil)
        Task {
            do {
                let text = SecretString(try await read())
                withAnimation(.snappy) { key = text }
            } catch {
                Haptics.warning()
                withAnimation(.snappy) { problem = error.localizedDescription }
            }
        }
    }

    private func importKey() async throws {
        let key = key, typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        do {
            let id = try await vault.change(.none) {
                try $0.importSigningIdentity(name: typed.isEmpty ? NewIdentityKind.signing.suggestedName : typed, privateKey: key)
            }
            dismiss()
            onImported(id)
        } catch let error as KeyForgeError where [.damaged, .unsupported, .alreadyExists].contains(error.code) {
            // Celle-ci n'entrera pas : elle n'a pas à rester en mémoire.
            Haptics.warning()
            withAnimation(.snappy) { (self.key, problem) = ("", error.localizedDescription) }
        }
    }
}

/// Une clé privée OpenSSH, collée ou lue dans un fichier.
struct ImportSshKeyView: View {
    let onImported: (UUID) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss
    @State private var key: SecretString = ""
    /// Ce que dit la clé, sans l'ouvrir.
    @State private var details: SshKey?
    @State private var phrase: SecretString = ""
    @State private var needsPhrase = false
    @State private var name = ""
    @State private var problem: String?
    @State private var isPicking = false

    var body: some View {
        ForgeSheet(title: "Importer une clé SSH") {
            ForgeSection(title: "La clé privée", symbol: "terminal.fill") {
                ForgeNote("Au format OpenSSH, Ed25519 ou ECDSA P-256\u{A0}: le fichier id_ed25519 ou id_ecdsa, pas celui qui finit par .pub.")
                PasteOrFile { take { try Picked.pasted() } } pick: { isPicking = true }
                if let problem { ErrorLine(message: problem) }
                if let details {
                    FactRow(title: "Algorithme", value: details.algorithm, symbol: "function")
                    FactRow(title: "Empreinte", value: details.fingerprint, symbol: "touchid", isCode: true)
                }
            }
            if details != nil {
                ForgeSection(title: "L'importer", symbol: "tray.and.arrow.down.fill") {
                    WellField(title: "Son nom", text: $name)
                    if needsPhrase {
                        SecretInput(title: "Phrase de la clé", text: $phrase.value).inWell()
                        ForgeNote("Elle sert une fois, à ouvrir la clé, et n'est pas gardée\u{A0}: le coffre la chiffre à sa façon.")
                    }
                    WorkButton(title: "Importer", symbol: "tray.and.arrow.down.fill", isEnabled: !needsPhrase || !phrase.isEmpty) {
                        try await importKey()
                    }
                }
            }
        }
        .fileImporter(isPresented: $isPicking, allowedContentTypes: [.item]) { result in
            switch result {
            case .success(let url): take { try await Picked.text(url) }
            case .failure(let error): problem = error.localizedDescription
            }
        }
    }

    private func take(_ read: @escaping @MainActor () async throws -> String) {
        (key, details, phrase, needsPhrase, problem) = ("", nil, "", false, nil)
        Task {
            do {
                let text = SecretString(try await read())
                let found = try await Task.detached { try readSshKey(privateKey: text, passphrase: nil) }.value
                withAnimation(.snappy) { (key, details) = (text, found) }
            } catch {
                Haptics.warning()
                withAnimation(.snappy) { problem = error.localizedDescription }
            }
        }
    }

    private func importKey() async throws {
        let (key, phrase) = (key, phrase), typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        do {
            let id = try await vault.change(.none) {
                try $0.importSshIdentity(
                    name: typed.isEmpty ? NewIdentityKind.ssh(.ed25519).suggestedName : typed, privateKey: key,
                    passphrase: phrase.isEmpty ? nil : phrase
                )
            }
            dismiss()
            onImported(id)
        } catch let error as KeyForgeError where error.code == .passphraseRequired {
            withAnimation(.snappy) { needsPhrase = true }
            throw error
        }
    }
}

/// Un certificat, avec ou sans sa clé privée.
struct ImportCertificateView: View {
    private enum Part {
        case certificate, privateKey
    }

    let onImported: (UUID) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss
    @State private var certificate: Data?
    @State private var details: Certificate?
    @State private var key: SecretString = ""
    @State private var name = ""
    @State private var problem: String?
    @State private var keyProblem: String?
    @State private var picking = Part.certificate
    @State private var isPicking = false

    var body: some View {
        ForgeSheet(title: "Importer un certificat") {
            ForgeSection(title: "Le certificat", symbol: "checkmark.seal.fill") {
                ForgeNote("Un fichier .pem, .crt ou .cer. D'une chaîne, KeyForge prend le premier.")
                source(.certificate)
                if let problem { ErrorLine(message: problem) }
                if let details {
                    FactRow(title: "Sujet", value: details.subject, symbol: "person.text.rectangle.fill")
                    FactRow(title: "Émetteur", value: details.issuer, symbol: "building.columns.fill")
                    if let date = details.notAfter {
                        FactRow(title: "Expire le", value: date.formatted(date: .long, time: .omitted), symbol: "calendar")
                        if date <= Date() { RemarkLine.warning("Ce certificat a expiré.") }
                    }
                }
            }
            if details != nil {
                ForgeSection(title: "Sa clé privée, si vous l'avez", symbol: "key.fill") {
                    source(.privateKey)
                    if !key.isEmpty {
                        Label("Clé privée jointe", systemImage: "checkmark.circle.fill")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(Color.success)
                    }
                    if let keyProblem { ErrorLine(message: keyProblem) }
                    ForgeNote("Au format PEM, sans phrase. Sans elle, KeyForge garde le certificat et surveille son échéance.")
                }
                ForgeSection(title: "L'importer", symbol: "tray.and.arrow.down.fill") {
                    WellField(title: "Son nom", text: $name)
                    WorkButton(title: "Importer", symbol: "tray.and.arrow.down.fill") { try await importIt() }
                }
            }
        }
        .fileImporter(isPresented: $isPicking, allowedContentTypes: [.item]) { result in
            // L'échec se dit comme celui d'une lecture.
            switch picking {
            case .certificate: read { try await Picked.data(result.get()) }
            case .privateKey: join { try await Picked.text(result.get()) }
            }
        }
    }

    private func source(_ part: Part) -> some View {
        PasteOrFile {
            switch part {
            case .certificate: read { Data(try Picked.pasted().utf8) }
            case .privateKey: join { try Picked.pasted() }
            }
        } pick: {
            (picking, isPicking) = (part, true)
        }
    }

    private func read(_ source: @escaping @MainActor () async throws -> Data) {
        (certificate, details, key, problem, keyProblem) = (nil, nil, "", nil, nil)
        Task {
            do {
                let data = try await source()
                let found = try await Task.detached { try readCertificate(certificate: data, privateKey: nil) }.value
                withAnimation(.snappy) { (certificate, details) = (data, found) }
            } catch {
                Haptics.warning()
                withAnimation(.snappy) { problem = error.localizedDescription }
            }
        }
    }

    /// La clé n'est prise que si elle va avec le certificat.
    private func join(_ source: @escaping @MainActor () async throws -> String) {
        guard let certificate else { return }
        (key, keyProblem) = ("", nil)
        Task {
            do {
                let text = SecretString(try await source())
                _ = try await Task.detached { try readCertificate(certificate: certificate, privateKey: text) }.value
                withAnimation(.snappy) { key = text }
            } catch {
                Haptics.warning()
                withAnimation(.snappy) { keyProblem = error.localizedDescription }
            }
        }
    }

    private func importIt() async throws {
        guard let certificate, let details else { return }
        let key = key, typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = typed.isEmpty ? details.subject : typed
        let id = try await vault.change(.none) {
            try $0.importCertificate(
                name: name.isEmpty ? "Certificat" : name, certificate: certificate, privateKey: key.isEmpty ? nil : key
            )
        }
        dismiss()
        onImported(id)
    }
}

/// Une identité déjà là prend la place d'une autre.
struct ReplaceIdentityView: View {
    let identity: IdentitySummary
    let successors: [IdentitySummary]
    /// Les contacts à prévenir.
    let toWarn: String?
    let onReplaced: (UUID) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var chosen: UUID?

    var body: some View {
        ForgeSheet(title: "Remplacer «\u{A0}\(identity.name)\u{A0}»") {
            ForgeSection(title: "Par laquelle\u{202F}?", symbol: "arrow.left.arrow.right") {
                ForEach(successors) { successor in
                    Button {
                        Haptics.selection()
                        withAnimation(.snappy) { chosen = successor.id }
                    } label: {
                        ForgeRowLabel(
                            title: successor.name, detail: successor.fingerprint,
                            symbol: chosen == successor.id ? "largecircle.fill.circle" : "circle",
                            tint: chosen == successor.id ? .ember : .outline
                        )
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(chosen == successor.id ? .isSelected : [])
                }
                ForgeNote("«\u{A0}\(identity.name)\u{A0}» reste dans KeyForge, marquée comme remplacée. Elle ne pourra pas reprendre du service.")
                if let toWarn { ForgeNote(toWarn) }
                WorkButton(title: "Remplacer", symbol: "arrow.left.arrow.right", isEnabled: chosen != nil, isDestructive: true) {
                    guard let chosen, await vault.authorize(.delete, reason: "Remplacez «\u{A0}\(identity.name)\u{A0}»") else { return }
                    let id = identity.id
                    try await vault.change(.none) { try $0.replaceIdentity(id: id, successor: chosen) }
                    Haptics.success()
                    toasts.show("«\u{A0}\(identity.name)\u{A0}» est remplacée", symbol: "arrow.left.arrow.right")
                    dismiss()
                    onReplaced(chosen)
                }
            }
        }
    }
}

/// Révoquer, pour toujours, en disant pourquoi.
struct RevokeIdentityView: View {
    let identity: IdentitySummary
    /// Les contacts à prévenir.
    let toWarn: String?
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var reason = ""
    @State private var isConfirming = false

    private var typed: String { reason.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        ForgeSheet(title: "Révoquer «\u{A0}\(identity.name)\u{A0}»") {
            ForgeSection(title: "Ce que cela change", symbol: "nosign") {
                RemarkLine.warning(consequence)
                if let toWarn { RemarkLine(toWarn, symbol: "person.2.fill") }
                ForgeNote("Une révocation ne se lève pas. Pour changer de clé sans soupçon, remplacez plutôt l'identité par une neuve.")
            }
            ForgeSection(title: "Pourquoi\u{202F}?", symbol: "text.quote") {
                ForEach(["Appareil perdu ou volé", "Quelqu'un a pu copier la clé", "Elle ne sert plus"], id: \.self) { usual in
                    Button {
                        Haptics.selection()
                        reason = usual
                    } label: {
                        Text(usual).wideLabel()
                    }
                    .buttonStyle(.bordered)
                    .tint(.ember)
                    .accessibilityAddTraits(reason == usual ? .isSelected : [])
                }
                WellField(title: "La raison", text: $reason)
                ForgeNote("Elle reste sur cet appareil.")
                Button(role: .destructive) {
                    isConfirming = true
                } label: {
                    Label("Révoquer pour toujours", systemImage: "nosign").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.danger)
                .disabled(typed.isEmpty)
            }
        }
        .confirmationDialog("Révoquer «\u{A0}\(identity.name)\u{A0}»\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible) {
            Button("Révoquer pour toujours", role: .destructive) { revoke() }
        } message: {
            Text(consequence)
        }
    }

    private var consequence: String {
        switch identity.identityType {
        case .brocolis: "Elle n'enverra plus et ne lira plus aucun message, même déjà envoyé. Prévenez vos contacts."
        case .ssh: "KeyForge ne peut pas la retirer de vos serveurs\u{A0}: enlevez-y vous-même sa clé publique."
        case .signing: "Elle ne signera plus. Prévenez ceux qui vérifient vos signatures\u{A0}: rien ne le leur dira."
        case .certificate: "Cela ne vaut que dans KeyForge\u{A0}: demandez aussi sa révocation à l'autorité qui l'a émis."
        }
    }

    private func revoke() {
        let id = identity.id, reason = typed
        Task {
            guard await vault.authorize(.delete, reason: "Révoquez «\u{A0}\(identity.name)\u{A0}»") else { return }
            do {
                try await vault.change(.none) { try $0.revokeIdentity(id: id, reason: reason) }
                Haptics.warning()
                toasts.show("Identité révoquée", symbol: "nosign")
                dismiss()
            } catch {
                toasts.show(error)
            }
        }
    }
}
