import SwiftUI
import UniformTypeIdentifiers

/// Ce qui est propre au type de l'entrée, dans l'éditeur.
struct ContentSection: View {
    @Binding var draft: ItemDraft
    let isNew: Bool

    var body: some View {
        switch draft.content {
        case .login(let login):
            LoginSections(draft: bind(login) { if case .login(let value) = $0 { value } else { nil } } set: { .login($0) }, isNew: isNew)
        case .note(let text):
            NoteSection(
                text: bind(text) { if case .note(let value) = $0 { value } else { nil } } set: { .note($0) },
                isOptional: draft.template != nil
            )
        case .payment(let card):
            PaymentSection(card: bind(card) { if case .payment(let value) = $0 { value } else { nil } } set: { .payment($0) })
        case .api(let secret):
            ApiSection(secret: bind(secret) { if case .api(let value) = $0 { value } else { nil } } set: { .api($0) })
        case .ssh(let key):
            SshSection(key: bind(key) { if case .ssh(let value) = $0 { value } else { nil } } set: { .ssh($0) })
        case .certificate(let certificate):
            CertificateSection(
                certificate: bind(certificate) { if case .certificate(let value) = $0 { value } else { nil } } set: { .certificate($0) }
            )
        case .otp(let otp):
            OtpSection(otp: bind(otp) { if case .otp(let value) = $0 { value } else { nil } } set: { .otp($0) }, isNew: isNew)
        case .recovery(let codes):
            RecoverySection(codes: bind(codes) { if case .recovery(let value) = $0 { value } else { nil } } set: { .recovery($0) })
        case .fixed(let kind):
            Section {
                Label(kind.label, systemImage: kind.symbol).foregroundStyle(Color.textSecondary)
            } footer: {
                Text(kind == .document
                    ? "Le fichier se remplace depuis la fiche."
                    : "Son contenu ne se modifie pas. Le reste de l'entrée, si.").formNote()
            }
        }
    }

    /// `current` sert le temps qu'un champ se ferme, si le contenu a changé de type.
    private func bind<Value>(
        _ current: Value, get: @escaping (ContentDraft) -> Value?, set: @escaping (Value) -> ContentDraft
    ) -> Binding<Value> {
        Binding(get: { get(draft.content) ?? current }, set: { draft.content = set($0) })
    }
}

// MARK: - Identifiant

private struct LoginSections: View {
    @Binding var draft: LoginDraft
    let isNew: Bool
    @State private var original: LoginDraft?
    @State private var spin = 0.0
    @State private var isScanning = false
    @State private var forge: PasswordForge
    @State private var isShown: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(draft: Binding<LoginDraft>, isNew: Bool) {
        _draft = draft
        self.isNew = isNew
        _forge = State(initialValue: PasswordForge(draft.wrappedValue))
        _isShown = State(initialValue: isNew)
    }

    var body: some View {
        account
        password
        oneTimeCode
    }

    private var account: some View {
        Section {
            TextField("Identifiant ou e-mail", text: $draft.username, prompt: .hint("Identifiant ou e-mail"))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .keyboardType(.emailAddress)
                .textContentType(.username)
            ForEach(draft.urls.indices, id: \.self) { index in
                TextField("Site web", text: site(index), prompt: .hint("Site web"))
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .keyboardType(.URL)
            }
            if draft.urls.last?.isEmpty == false {
                Button { draft.urls.append("") } label: { Label("Ajouter un site", systemImage: "plus") }
            }
        } header: {
            Text("Compte").formNote()
        }
    }

    /// Une ligne peut disparaître pendant que son champ se ferme.
    private func site(_ index: Int) -> Binding<String> {
        Binding(
            get: { draft.urls.indices.contains(index) ? draft.urls[index] : "" },
            set: { if draft.urls.indices.contains(index) { draft.urls[index] = $0 } }
        )
    }

    private var password: some View {
        Section {
            // Un mot de passe neuf se montre : il vient d'être forgé, ou se tape. L'ancien se demande.
            SecretInput(title: "Mot de passe", text: $draft.password.value, reveals: $isShown)
            StrengthBar(strength: .of(draft.password), height: 6)
            Button {
                Haptics.tap(.medium)
                withAnimation(reduceMotion ? nil : .spring(response: 0.6, dampingFraction: 0.6)) { spin += 360 }
                draw()
            } label: {
                Label {
                    Text("Générer un mot de passe")
                } icon: {
                    Image(systemName: "arrow.triangle.2.circlepath").rotationEffect(.degrees(spin))
                }
            }
            DisclosureGroup {
                PasswordControls(options: options).padding(.vertical, 8)
            } label: {
                Label("Réglages", systemImage: "slider.horizontal.3")
            }
            // Sous les réglages : apparu au premier cran du curseur, il ne le déplace pas.
            if forge.canRestore(over: draft.password) {
                Button {
                    Haptics.tap()
                    forge.restore(over: &draft.password)
                    isShown = isNew || draft.password == forge.drawn
                } label: {
                    Label("Remettre le précédent", systemImage: "arrow.uturn.backward")
                }
            }
        } header: {
            Text("Mot de passe").formNote()
        } footer: {
            if let summary = forge.summary(of: draft.password) { Text(summary).formNote() }
        }
    }

    /// Un réglage changé tire un autre mot de passe ; ouvrir les réglages ne change rien.
    private var options: Binding<PasswordOptions> {
        Binding(
            get: { forge.options },
            set: { new in
                guard new != forge.options else { return }
                forge.options = new
                draw()
            }
        )
    }

    private func draw() {
        forge.draw(replacing: &draft.password)
        isShown = true
    }

    private var oneTimeCode: some View {
        Section {
            SecretInput(title: "Clé secrète ou lien otpauth://", text: $draft.otp.value, isShown: isNew)
            Button { isScanning = true } label: {
                Label("Scanner le QR code du site", systemImage: "qrcode.viewfinder")
            }
            CodeSettingsGroup(settings: $draft.codeSettings, key: draft.otp)
            if let original, let problem = draft.codeProblem(since: original) {
                Label(problem, systemImage: "exclamationmark.triangle.fill")
                    .font(.footnote)
                    .foregroundStyle(Color.warning)
            } else if draft.hasCode {
                OneTimeCodeCard(source: .link(draft.codeLink))
            }
        } header: {
            Text("Code de validation (2FA)").formNote()
        } footer: {
            Text("Sur le site, activez la validation en deux étapes avec une «\u{A0}application d'authentification\u{A0}», puis scannez son QR code ou collez la clé qu'il affiche. KeyForge calcule alors le code sur cet appareil et le propose au-dessus du clavier.").formNote()
        }
        .onAppear { if original == nil { original = isNew ? LoginDraft() : draft } }
        .sheet(isPresented: $isScanning) {
            QRScannerSheet { text in draft.takeCode(SecretString(text)) }
        }
    }
}

// MARK: - Note, carte, clé d'API

private struct NoteSection: View {
    @Binding var text: SecretString
    /// Un modèle a déjà ses champs.
    var isOptional = false

    var body: some View {
        Section {
            TextField(
                "Contenu", text: $text.value, prompt: .hint(isOptional ? "Le reste (facultatif)" : "Le texte à garder secret"),
                axis: .vertical
            )
            .lineLimit((isOptional ? 2 : 6)...20)
        } header: {
            Text("Contenu").formNote()
        } footer: {
            Text("Masqué sur la fiche jusqu'à ce que vous le demandiez.").formNote()
        }
    }
}

private struct PaymentSection: View {
    @Binding var card: PaymentDraft

    var body: some View {
        Section {
            TextField("Titulaire", text: $card.holder, prompt: .hint("Titulaire"))
                .textInputAutocapitalization(.words)
                .textContentType(.name)
            SecretInput(title: "Numéro", text: $card.number.value, keyboard: .numbersAndPunctuation, isShown: card.number.isEmpty)
            if card.looksMistyped {
                Label("Ce numéro a sans doute une faute de frappe.", systemImage: "exclamationmark.triangle.fill")
                    .font(.footnote)
                    .foregroundStyle(Color.warning)
            }
            Picker("Mois d'expiration", selection: $card.month) {
                Text("—").tag(0)
                ForEach(Array(1...12), id: \.self) { Text(String(format: "%02d", $0)).tag($0) }
            }
            Picker("Année d'expiration", selection: $card.year) {
                Text("—").tag(0)
                ForEach(card.years(), id: \.self) { Text(String($0)).tag($0) }
            }
        } header: {
            Text("Carte").formNote()
        } footer: {
            if (card.month > 0) != (card.year > 0) {
                Text("Choisissez le mois et l'année pour que l'échéance soit gardée.").formNote()
            }
        }
        Section {
            SecretInput(title: "Cryptogramme", text: $card.securityCode.value, keyboard: .numberPad)
            SecretInput(title: "Code secret", text: $card.pin.value, keyboard: .numberPad)
        } header: {
            Text("Codes").formNote()
        }
    }
}

private struct ApiSection: View {
    @Binding var secret: ApiSecretDraft
    /// Le nom de son projet, dès qu'il est lu.
    @State private var project: String?
    @Environment(VaultStore.self) private var vault

    var body: some View {
        Section {
            TextField("Nom", text: $secret.name, prompt: .hint("Nom (ex. STRIPE_SECRET_KEY)"))
                .font(.system(.body, design: .monospaced))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            SecretInput(title: "Valeur", text: $secret.value.value, allowsLines: true)
            TextField("Service", text: $secret.service, prompt: .hint("Service (ex. Stripe)"))
            TextField("Environnement", text: $secret.environment, prompt: .hint("Environnement (ex. production)"))
                .textInputAutocapitalization(.never)
                .disabled(secret.project != nil)
            Picker("À renouveler", selection: $secret.rotateEveryDays) {
                Text("Jamais").tag(UInt32?.none)
                ForEach(secret.periods, id: \.self) { Text("Tous les \($0) jours").tag(Optional($0)) }
            }
        } header: {
            Text("Clé d'API").formNote()
        } footer: {
            if let id = secret.project {
                Text("Cette clé appartient \(project.map { "au projet «\u{A0}\($0)\u{A0}»" } ?? "à un projet")\u{A0}: son environnement se choisit dans l'outil Développeur.")
                    .formNote()
                    .task { project = try? await vault.read { try $0.project(id).name } }
            }
        }
    }
}

// MARK: - Clé SSH, certificat

/// Un texte PEM : collé, ou lu dans un fichier.
private struct PemField: View {
    let title: String
    let hint: String
    @Binding var text: String
    /// Lit ce que contient le fichier choisi, hors du fil principal.
    var read: @Sendable (Data) throws -> String = PemField.text
    @State private var isPicking = false
    @State private var problem: String?

    var body: some View {
        TextField(title, text: $text, prompt: .hint(hint), axis: .vertical)
            .font(.system(.footnote, design: .monospaced))
            .lineLimit(3...8)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .accessibilityLabel(title)
        Button { isPicking = true } label: { Label("Lire dans un fichier", systemImage: "folder") }
            .fileImporter(isPresented: $isPicking, allowedContentTypes: [.data]) { result in
                problem = nil
                let read = read
                Task {
                    do {
                        let file = PickedFile(url: try result.get())
                        text = try await Task.detached { try read(file.data()) }.value
                    } catch {
                        problem = error.localizedDescription
                    }
                }
            }
        if let problem {
            ErrorLine(message: problem)
        }
    }

    @Sendable nonisolated static func text(_ data: Data) throws -> String {
        guard let text = String(data: data, encoding: .utf8) else { throw CocoaError(.fileReadInapplicableStringEncoding) }
        return text
    }
}

/// Une clé déjà rangée ne se montre pas dans l'éditeur ; on la remplace, ou on n'y touche pas. L'éditeur
/// retient celle qu'il remplace, le temps de la saisie.
private struct KeptKey: View {
    let title: String
    let replace: () -> Void

    var body: some View {
        AdaptiveRow {
            Label(title, systemImage: "key.fill")
            Spacer(minLength: 0)
            Button(action: replace) { Text("Remplacer").barLabel() }.buttonStyle(.bordered).tint(.ember)
        }
    }
}

/// Renonce à remplacer une clé.
private struct KeepKeyButton: View {
    let action: () -> Void

    var body: some View {
        Button(action: action) { Label("Garder la clé enregistrée", systemImage: "arrow.uturn.backward") }
    }
}

/// Ce que le cœur lit d'une clé ou d'un certificat, dès que la saisie se pose.
private struct Reading<Draft: Equatable & Sendable>: View {
    let draft: Draft
    let isEmpty: Bool
    let read: @Sendable (Draft) throws -> [String]
    @State private var lines: [String] = []
    @State private var problem: String?

    var body: some View {
        Group {
            if let problem {
                Label(problem, systemImage: "exclamationmark.triangle.fill").foregroundStyle(Color.warning)
            } else if !lines.isEmpty {
                Label {
                    VStack(alignment: .leading, spacing: 2) { ForEach(lines, id: \.self) { Text($0) } }
                } icon: {
                    Image(systemName: "checkmark.seal.fill").foregroundStyle(Color.success)
                }
                .accessibilityElement(children: .combine)
            }
        }
        .font(.footnote)
        .task(id: draft) {
            guard !isEmpty else { return (lines, problem) = ([], nil) }
            try? await Task.sleep(for: .milliseconds(400))
            guard !Task.isCancelled else { return }
            let draft = draft, read = read
            let result = await Task.detached { Result { try read(draft) } }.value
            guard !Task.isCancelled else { return }
            switch result {
            case .success(let found): (lines, problem) = (found, nil)
            case .failure(let error): (lines, problem) = ([], error.localizedDescription)
            }
        }
    }
}

private struct SshSection: View {
    @Binding var key: SshKeyDraft
    /// Décidé à l'ouverture : une clé en cours de saisie n'est pas une clé enregistrée.
    @State private var isKept: Bool
    /// La clé enregistrée, pendant qu'une autre la remplace.
    @State private var replaced: SshKeyDraft?

    init(key: Binding<SshKeyDraft>) {
        _key = key
        _isKept = State(initialValue: !key.wrappedValue.privateKey.isBlank)
    }

    var body: some View {
        Section {
            if isKept {
                KeptKey(title: "Clé privée enregistrée") {
                    (replaced, isKept) = (key, false)
                    key = SshKeyDraft()
                }
            } else {
                PemField(title: "Clé privée", hint: "-----BEGIN OPENSSH PRIVATE KEY-----", text: $key.privateKey.value)
                SecretInput(title: "Phrase de la clé, si elle en a une", text: $key.passphrase.value)
                if let old = replaced {
                    KeepKeyButton {
                        key = old
                        (replaced, isKept) = (nil, true)
                    }
                }
            }
            Reading(draft: key, isEmpty: key.privateKey.isBlank) { draft in
                let key = try draft.read()
                return [key.algorithm, key.fingerprint]
            }
        } header: {
            Text("Clé SSH").formNote()
        } footer: {
            Text("Au format OpenSSH. KeyForge la garde telle quelle, et en tire la clé publique et l'empreinte. Pour créer une clé neuve, utilisez l'outil Identités.").formNote()
        }
    }
}

private struct CertificateSection: View {
    @Binding var certificate: CertificateDraft

    var body: some View {
        Section {
            // Un fichier `.der` devient du texte PEM.
            PemField(title: "Certificat", hint: "-----BEGIN CERTIFICATE-----", text: $certificate.pem) { data in
                try readCertificate(certificate: data, privateKey: nil).pem
            }
            Reading(draft: certificate, isEmpty: certificate.pem.trimmed.isEmpty) { draft in
                let read = try draft.read()
                let end = read.notAfter.map { "Expire le \($0.formatted(date: .long, time: .omitted))" }
                return [read.subject, end].compactMap { $0 }
            }
        } header: {
            Text("Certificat").formNote()
        } footer: {
            Text("En PEM ou en DER, seul ou avec sa chaîne. Le sujet, l'émetteur et l'échéance en sont lus.").formNote()
        }
        CertificateKeySection(key: $certificate.privateKey)
    }
}

private struct CertificateKeySection: View {
    @Binding var key: SecretString
    @State private var isKept: Bool
    /// La clé enregistrée, pendant qu'une autre la remplace.
    @State private var replaced: SecretString?

    init(key: Binding<SecretString>) {
        _key = key
        _isKept = State(initialValue: !key.wrappedValue.isEmpty)
    }

    var body: some View {
        Section {
            if isKept {
                KeptKey(title: "Clé privée enregistrée") {
                    (replaced, isKept) = (key, false)
                    key = ""
                }
            } else {
                PemField(title: "Clé privée", hint: "-----BEGIN PRIVATE KEY----- (facultatif)", text: $key.value)
                if let old = replaced {
                    KeepKeyButton {
                        key = old
                        (replaced, isKept) = (nil, true)
                    }
                }
            }
        } header: {
            Text("Clé privée du certificat").formNote()
        } footer: {
            if replaced != nil, key.isBlank {
                Text("Laissée vide, la clé privée sera retirée de l'entrée.").formNote()
            }
        }
    }
}

// MARK: - Codes

/// Les réglages d'une clé secrète seule, repliés : le plus souvent, le site n'en dit rien.
struct CodeSettingsGroup: View {
    @Binding var settings: CodeSettings
    let key: SecretString
    @State var isOpen = false

    var body: some View {
        if CodeSettings.apply(to: key) {
            DisclosureGroup(isExpanded: $isOpen) {
                Picker("Algorithme", selection: $settings.algorithm) {
                    ForEach(OtpAlgorithm.allCases, id: \.self) { Text($0.label).tag($0) }
                }
                Picker("Longueur", selection: $settings.digits) {
                    ForEach([UInt8](6...8), id: \.self) { Text("\($0) chiffres").tag($0) }
                }
                Picker("Nouveau code", selection: $settings.isCounter) {
                    Text("Avec l'heure").tag(false)
                    Text("À compteur").tag(true)
                }
                // L'un à la place de l'autre, à la même hauteur.
                if settings.isCounter {
                    TextOption(title: "Compteur du prochain code", text: $settings.counter, hint: "0", keyboard: .numberPad)
                } else {
                    TextOption(title: "Période, en secondes", text: $settings.period, hint: "30", keyboard: .numberPad)
                }
            } label: {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Réglages du code")
                    Text(settings.summary).font(.footnote).foregroundStyle(Color.textSecondary)
                }
                .accessibilityElement(children: .combine)
            }
        }
    }
}

private struct OtpSection: View {
    @Binding var otp: OtpDraft
    let isNew: Bool
    @State private var isScanning = false

    var body: some View {
        Section {
            Button { isScanning = true } label: { Label("Scanner le QR code", systemImage: "qrcode.viewfinder") }
            SecretInput(title: "Clé secrète ou lien otpauth://", text: $otp.text.value, isShown: isNew)
            CodeSettingsGroup(settings: $otp.settings, key: otp.text)
            if let export = otp.export, export.entries.count > 1 {
                ForEach(export.entries.indices, id: \.self) { index in
                    let code = export.entries[index]
                    Label([code.issuer, code.account].filter { !$0.isEmpty }.joined(separator: " · "), systemImage: "clock.badge.checkmark.fill")
                }
            } else if otp.details != nil {
                switch Result(catching: { try otp.settings.link(for: otp.text) }) {
                case .success(let link):
                    OneTimeCodeCard(source: .link(link))
                case .failure(let error):
                    Label(error.localizedDescription, systemImage: "exclamationmark.triangle.fill")
                        .font(.footnote)
                        .foregroundStyle(Color.warning)
                }
                if otp.isAnonymous {
                    TextField("Compte", text: $otp.account, prompt: .hint("Compte (facultatif)"))
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                }
            } else if !otp.text.isBlank, otp.export == nil {
                Label("Ni un lien otpauth://, ni une clé secrète.", systemImage: "exclamationmark.triangle.fill")
                    .font(.footnote)
                    .foregroundStyle(Color.warning)
            }
            if let export = otp.export {
                ForEach(export.skipped.indices, id: \.self) { index in
                    Label("\(export.skipped[index].issuer)\u{A0}: \(export.skipped[index].reason)", systemImage: "exclamationmark.triangle.fill")
                        .font(.footnote)
                        .foregroundStyle(Color.warning)
                }
                if export.total > 1 {
                    Text("QR code \(export.index + 1) sur \(export.total) de cet export\u{A0}: enregistrez celui-ci, puis scannez les autres.")
                        .font(.footnote)
                        .foregroundStyle(Color.textSecondary)
                }
            }
        } header: {
            Text("Code de validation").formNote()
        } footer: {
            Text("Le QR code d'un site, un lien, une clé secrète, ou l'export de Google Authenticator\u{A0}: chaque code de l'export devient alors une entrée.").formNote()
        }
        .sheet(isPresented: $isScanning) {
            QRScannerSheet { text in (otp.text, otp.settings) = (SecretString(text), CodeSettings()) }
        }
    }
}

private struct RecoverySection: View {
    @Binding var codes: RecoveryDraft

    var body: some View {
        Section {
            TextField("Service", text: $codes.service, prompt: .hint("Service (ex. GitHub)"))
            TextField("Codes de secours", text: $codes.list.value, prompt: .hint("Un code par ligne"), axis: .vertical)
                .font(.system(.body, design: .monospaced))
                .lineLimit(4...16)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
        } header: {
            Text("Codes de secours").formNote()
        } footer: {
            Text(codes.count > 0
                ? "\(counted(codes.count, "code lu", "codes lus")). Un code déjà coché le reste."
                : "Collez la liste que le site vous a donnée, un code par ligne.").formNote()
        }
    }
}
