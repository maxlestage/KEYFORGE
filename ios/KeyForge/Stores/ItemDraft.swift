import Foundation

/// Ce qu'un éditeur montre et change d'une entrée, quel que soit son type.
///
/// Comme pour `LoginDraft`, l'entrée n'est pas gardée pendant la saisie : seuls les champs réellement
/// changés sont reportés sur celle qui est relue au moment d'enregistrer. Lire une clé SSH ou un
/// certificat est long : `apply` et `items` s'appellent hors du fil principal.
struct ItemDraft: Equatable, Sendable {
    var title = ""
    var content: ContentDraft
    var notes: SecretString = ""
    var tags: [String] = []
    /// L'étiquette en cours de frappe : elle compte, même sans avoir été validée.
    var typedTag = ""
    var folder = ""
    var fields: [FieldDraft] = []
    /// L'échéance choisie. Celle d'une carte ou d'un certificat se lit dans son contenu.
    var expiresAt: Date?
    var isFavorite = false
    /// Le modèle d'une note neuve : ses champs laissés vides ne se rangent pas.
    private(set) var template: ItemTemplate?

    init(_ item: Item) {
        title = item.title
        content = ContentDraft(item)
        notes = item.notes
        tags = item.tags
        folder = item.folder
        // D'où vient une entrée reçue ne se modifie pas.
        fields = item.fields.filter { $0.label != Inbox.label }.map(FieldDraft.init)
        expiresAt = item.expiresAt
        isFavorite = item.favorite
    }

    init(_ login: LoginDraft) {
        title = login.title
        content = .login(login)
        notes = login.notes
        isFavorite = login.isFavorite
    }

    /// Une saisie vide. `nil` : ce type ne se saisit pas (document, passkey, identité).
    init?(new kind: ItemKind) {
        guard let content = ContentDraft(new: kind) else { return nil }
        self.content = content
    }

    /// Une note neuve, avec les champs de ce modèle.
    init(new template: ItemTemplate) {
        (title, content, fields) = (template.label, .note(""), template.drafts)
        self.template = template
    }

    var kind: ItemKind { content.kind }

    /// Le titre saisi, ou le nom que le contenu porte déjà : le service d'un code, un site…
    var fullTitle: String {
        let title = title.trimmed
        return title.isEmpty ? content.name : title
    }

    var fullTags: [String] {
        tags + typedTag.split(separator: ",").map { String($0).trimmed }.filter { !$0.isEmpty }
    }

    /// L'identifiant, avec ce que l'éditeur garde pour tous les types.
    private func complete(_ login: LoginDraft) -> LoginDraft {
        var login = login
        (login.title, login.notes, login.isFavorite) = (title, notes, isFavorite)
        return login
    }

    // MARK: Contrôler

    /// Pourquoi l'entrée ne s'enregistre pas encore ; `original` nul : elle est neuve. Une clé SSH ou un
    /// certificat ne se vérifie qu'à l'enregistrement.
    func problem(since original: ItemDraft?) -> String? {
        if fullTitle.isEmpty { return "Donnez un titre à cette entrée." }
        if fields != original?.fields, fields.contains(where: { $0.label.trimmed.isEmpty && !$0.value.isEmpty }) {
            return "Donnez un nom à chaque champ."
        }
        // Un contenu incomplet qui était déjà là n'empêche pas de changer le reste.
        if content == original?.content { return nil }
        // Les champs d'une note suffisent.
        if case .note(let text) = content, text.isBlank {
            if fields.contains(where: { !$0.value.isBlank }) { return nil }
            if template != nil { return "Remplissez au moins un champ." }
        }
        guard case .login(let new) = content else {
            if case .otp(let otp) = content, content.missing == nil { return otp.problem(isNew: original == nil) }
            // Ce qui manquait déjà, dans une entrée importée, n'empêche pas de compléter le reste.
            return original?.content.missing == nil ? content.missing : nil
        }
        var login = complete(new)
        login.title = fullTitle
        var old = LoginDraft()
        if let original, case .login(let content) = original.content {
            old = original.complete(content)
            if old.password.isEmpty, !old.hasCode { return login.codeProblem(since: old) }
        }
        if let problem = login.codeProblem(since: old) { return problem }
        return login.canBeSaved(since: old) ? nil : "Il faut un mot de passe ou un code de validation."
    }

    // MARK: Enregistrer

    /// Reporte sur `item`, relue à l'instant, ce qui a changé depuis `original`. Faux si elle a changé de
    /// type : elle n'est pas touchée.
    func apply(to item: inout Item, since original: ItemDraft) throws -> Bool {
        guard item.payload.kind == kind else { return false }
        if case .login(let new) = content, case .login(let old) = original.content {
            _ = complete(new).apply(to: &item, since: original.complete(old))
        } else {
            try content.apply(to: &item.payload, since: original.content, title: fullTitle)
        }
        if title != original.title { item.title = fullTitle }
        if notes != original.notes { item.notes = notes }
        if fullTags != original.tags { item.tags = fullTags }
        if folder != original.folder { item.folder = folder }
        if fields != original.fields { item.fields = fullFields + item.fields.filter { $0.label == Inbox.label } }
        if expiresAt != original.expiresAt { item.expiresAt = expiresAt }
        if isFavorite != original.isFavorite { item.favorite = isFavorite }
        return true
    }

    private var fullFields: [CustomField] {
        fields.filter { !$0.label.trimmed.isEmpty && (template == nil || !$0.value.isBlank) }
            .map { CustomField(label: $0.label.trimmed, value: $0.value, hidden: $0.isHidden) }
    }

    /// Les entrées neuves de cette saisie : une, ou une par code d'un export de Google Authenticator.
    func items(in vault: UUID) throws -> [Item] {
        if case .otp(let otp) = content, let export = otp.export, export.entries.count > 1 {
            return export.entries.map { code in
                let name = [code.issuer, code.account].first { !$0.isEmpty } ?? fullTitle
                return dress(newItem(vault: vault, title: name, payload: .otp(Otp(uri: code.uri))))
            }
        }
        var payload = content.empty
        if case .login(let login) = content {
            var login = complete(login)
            login.title = fullTitle
            payload = login.payload
        } else {
            try content.apply(to: &payload, since: ContentDraft(new: kind) ?? content, title: fullTitle)
        }
        return [dress(newItem(vault: vault, title: fullTitle, payload: payload))]
    }

    private func dress(_ item: Item) -> Item {
        var item = item
        item.notes = notes
        item.tags = fullTags
        item.folder = folder
        item.fields = fullFields
        item.expiresAt = expiresAt
        item.favorite = isFavorite
        return item
    }
}

/// Un champ libre, en cours de saisie.
struct FieldDraft: Equatable, Identifiable, Sendable {
    let id: UUID
    /// Sur une ligne : le champ de saisie en montre plusieurs quand le nom est long, et la touche Retour en ajouterait.
    var label = "" {
        didSet {
            if label.contains(where: \.isNewline) { label = label.split(whereSeparator: \.isNewline).joined(separator: " ") }
        }
    }
    var value: SecretString = ""
    var isHidden = true

    init() { id = UUID() }

    init(_ field: CustomField) {
        id = UUID()
        (label, value, isHidden) = (field.label, field.value, field.hidden)
    }
}

// MARK: - Contenu

/// Ce qui est propre à chaque type.
enum ContentDraft: Equatable, Sendable {
    case login(LoginDraft)
    case note(SecretString)
    case payment(PaymentDraft)
    case api(ApiSecretDraft)
    case ssh(SshKeyDraft)
    case certificate(CertificateDraft)
    case otp(OtpDraft)
    case recovery(RecoveryDraft)
    /// Un document, une passkey, une identité : seul ce qui les entoure se modifie.
    case fixed(ItemKind)

    /// Les types que l'utilisateur saisit, dans l'ordre où ils se proposent.
    static let kinds: [ItemKind] = [
        .login, .payment, .secureNote, .otp, .recovery, .apiSecret, .sshKey, .certificate,
    ]

    init(_ item: Item) {
        switch item.payload {
        case .login: self = .login(LoginDraft(item) ?? LoginDraft())
        case .secureNote(let note): self = .note(note.content)
        case .payment(let card): self = .payment(PaymentDraft(card))
        case .apiSecret(let secret): self = .api(ApiSecretDraft(secret))
        case .sshKey(let key): self = .ssh(SshKeyDraft(privateKey: key.privateKey, passphrase: key.passphrase))
        case .certificate(let certificate):
            self = .certificate(CertificateDraft(pem: certificate.pem, privateKey: certificate.privateKey))
        case .otp(let otp): self = .otp(OtpDraft(text: otp.uri))
        case .recovery(let codes): self = .recovery(RecoveryDraft(codes))
        case .document, .passkey, .identity: self = .fixed(item.payload.kind)
        }
    }

    init?(new kind: ItemKind) {
        switch kind {
        case .login: self = .login(.forged(.saved))
        case .secureNote: self = .note("")
        case .payment: self = .payment(PaymentDraft())
        case .apiSecret: self = .api(ApiSecretDraft())
        case .sshKey: self = .ssh(SshKeyDraft())
        case .certificate: self = .certificate(CertificateDraft())
        case .otp: self = .otp(OtpDraft())
        case .recovery: self = .recovery(RecoveryDraft())
        case .document, .passkey, .identity: return nil
        }
    }

    var kind: ItemKind {
        switch self {
        case .login: .login
        case .note: .secureNote
        case .payment: .payment
        case .api: .apiSecret
        case .ssh: .sshKey
        case .certificate: .certificate
        case .otp: .otp
        case .recovery: .recovery
        case .fixed(let kind): kind
        }
    }

    /// De quoi nommer l'entrée quand elle n'a pas de titre.
    fileprivate var name: String {
        switch self {
        case .login(let login):
            login.urls.lazy.compactMap(ExportedLogin.address).compactMap(\.host).first ?? ""
        case .api(let secret): secret.service.trimmed.isEmpty ? secret.name.trimmed : secret.service.trimmed
        case .otp(let otp): otp.name
        case .recovery(let codes): codes.service.trimmed
        case .note, .payment, .ssh, .certificate, .fixed: ""
        }
    }

    /// Ce qui manque pour que l'entrée ait un sens.
    fileprivate var missing: String? {
        switch self {
        case .note(let text): text.isBlank ? "Écrivez le contenu de la note." : nil
        case .payment(let card): card.number.isBlank ? "Il faut le numéro de la carte." : nil
        case .api(let secret): secret.value.isBlank ? "Il faut la valeur de la clé." : nil
        case .ssh(let key): key.privateKey.isBlank ? "Collez ou importez la clé privée." : nil
        case .certificate(let certificate): certificate.pem.trimmed.isEmpty ? "Collez ou importez le certificat." : nil
        case .otp(let otp): otp.text.isBlank ? "Scannez le QR code du site, ou collez sa clé secrète." : nil
        case .recovery(let codes): codes.list.isBlank ? "Collez les codes de secours." : nil
        case .login, .fixed: nil
        }
    }

    /// Un contenu vide de ce type.
    fileprivate var empty: Payload {
        switch self {
        case .login: .login(Login())
        case .note: .secureNote(SecureNote(content: ""))
        case .payment: .payment(Payment())
        case .api: .apiSecret(ApiSecret(name: "", value: ""))
        case .ssh: .sshKey(SshKey(algorithm: "", publicKey: "", privateKey: "", fingerprint: ""))
        case .certificate: .certificate(Certificate(pem: "", subject: "", issuer: "", fingerprint: ""))
        case .otp: .otp(Otp(uri: ""))
        case .recovery, .fixed: .recovery(RecoveryCodes(service: "", codes: []))
        }
    }

    fileprivate func apply(to payload: inout Payload, since original: ContentDraft, title: String) throws {
        guard self != original else { return }
        switch (self, original, payload) {
        case (.note(let text), _, .secureNote):
            payload = .secureNote(SecureNote(content: text))
        case (.payment(let new), .payment(let old), .payment(var card)):
            new.apply(to: &card, since: old)
            payload = .payment(card)
        case (.api(let new), .api(let old), .apiSecret(var secret)):
            new.apply(to: &secret, since: old)
            payload = .apiSecret(secret)
        case (.ssh(let key), _, .sshKey):
            payload = .sshKey(try key.read())
        case (.certificate(let certificate), _, .certificate):
            payload = .certificate(try certificate.read())
        case (.otp(let otp), _, .otp):
            payload = .otp(Otp(uri: try otp.link(title: title)))
        case (.recovery(let new), .recovery(let old), .recovery(var codes)):
            try new.apply(to: &codes, since: old)
            payload = .recovery(codes)
        default:
            break
        }
    }
}

struct PaymentDraft: Equatable, Sendable {
    var holder = ""
    var number: SecretString = ""
    /// Zéro : pas renseigné.
    var month = 0
    var year = 0
    var securityCode: SecretString = ""
    var pin: SecretString = ""

    init() {}

    init(_ card: Payment) {
        (holder, number, securityCode, pin) = (card.holder, card.number, card.securityCode, card.pin)
        (month, year) = (Int(card.expiryMonth), Int(card.expiryYear))
    }

    func apply(to card: inout Payment, since original: PaymentDraft) {
        if holder != original.holder { card.holder = holder.trimmed }
        if number != original.number { card.number = SecretString(number.value.trimmed) }
        if (month, year) != (original.month, original.year) {
            // Une moitié d'échéance ne dit rien.
            let isKnown = month > 0 && year > 0
            card.expiryMonth = isKnown ? UInt8(clamping: month) : 0
            card.expiryYear = isKnown ? UInt16(clamping: year) : 0
        }
        if securityCode != original.securityCode { card.securityCode = securityCode }
        if pin != original.pin { card.pin = pin }
    }

    /// Vrai si le numéro a sans doute une faute de frappe : sa somme de contrôle (Luhn) est fausse.
    var looksMistyped: Bool {
        let digits = number.value.filter { !" -".contains($0) }
        guard digits.count >= 12, digits.allSatisfy({ $0.isASCII && $0.isNumber }) else { return false }
        let sum = digits.reversed().compactMap(\.wholeNumberValue).enumerated().reduce(0) { sum, digit in
            let value = digit.offset % 2 == 0 ? digit.element : digit.element * 2
            return sum + (value > 9 ? value - 9 : value)
        }
        return sum % 10 != 0
    }

    /// Les années à proposer, celle déjà saisie comprise.
    func years(from date: Date = Date()) -> [Int] {
        let now = Calendar(identifier: .gregorian).component(.year, from: date)
        return Set(Array(now...now + 20) + (year > 0 ? [year] : [])).sorted()
    }
}

struct ApiSecretDraft: Equatable, Sendable {
    var name = ""
    var value: SecretString = ""
    var service = ""
    var environment = ""
    var rotateEveryDays: UInt32?
    /// Rangé dans un projet : son environnement se change dans le projet.
    private(set) var project: UUID?

    init() {}

    init(_ secret: ApiSecret) {
        (name, value, service) = (secret.name, secret.value, secret.service)
        (environment, rotateEveryDays) = (secret.environment, secret.rotateEveryDays)
        project = secret.project
    }

    func apply(to secret: inout ApiSecret, since original: ApiSecretDraft) {
        if name != original.name { secret.name = name.trimmed }
        if value != original.value { secret.value = value }
        if service != original.service { secret.service = service.trimmed }
        if environment != original.environment, secret.project == nil { secret.environment = environment.trimmed }
        if rotateEveryDays != original.rotateEveryDays { secret.rotateEveryDays = rotateEveryDays }
    }

    /// Les périodes à proposer, celle en vigueur comprise.
    var periods: [UInt32] {
        Set([30, 60, 90, 180, 365] + (rotateEveryDays.map { [$0] } ?? [])).sorted()
    }
}

struct SshKeyDraft: Equatable, Sendable {
    var privateKey: SecretString = ""
    var passphrase: SecretString = ""

    /// Lit la clé, et essaie sa phrase si elle en a une. Long : hors du fil principal.
    func read() throws -> SshKey {
        try readSshKey(privateKey: privateKey, passphrase: passphrase.isEmpty ? nil : passphrase)
    }
}

struct CertificateDraft: Equatable, Sendable {
    var pem = ""
    var privateKey: SecretString = ""

    /// Lit le certificat, et vérifie que la clé est la sienne. Hors du fil principal.
    func read() throws -> Certificate {
        try readCertificate(certificate: Data(pem.utf8), privateKey: privateKey.isBlank ? nil : privateKey)
    }
}

struct OtpDraft: Equatable, Sendable {
    /// Un lien `otpauth://`, une clé secrète, ou l'export de Google Authenticator.
    var text: SecretString = ""
    /// Le compte, pour une clé secrète qui n'en dit rien.
    var account = ""
    /// Les réglages d'une clé secrète seule.
    var settings = CodeSettings()

    var details: OtpDetails? { text.isBlank ? nil : try? readOtp(text: text) }

    /// Les codes d'un export. `nil` : ce n'en est pas un, ou il est illisible.
    var export: OtpExport? { isOtpExport(text: text) ? try? readOtpExport(text: text) : nil }

    /// Une clé secrète nue ne dit ni le service ni le compte.
    var isAnonymous: Bool { details.map { $0.issuer.isEmpty && $0.account.isEmpty } ?? false }

    fileprivate var name: String {
        if let export { return export.entries.first.map { $0.issuer.isEmpty ? $0.account : $0.issuer } ?? "" }
        return details.map { $0.issuer.isEmpty ? $0.account : $0.issuer } ?? ""
    }

    fileprivate func problem(isNew: Bool) -> String? {
        do {
            if isOtpExport(text: text) {
                let export = try readOtpExport(text: text)
                if export.entries.isEmpty { return export.skipped.first?.reason ?? "Cet export est vide." }
                return isNew || export.entries.count == 1
                    ? nil : "Une entrée n'a qu'un code. Ajoutez ceux de cet export comme des entrées neuves."
            }
            _ = try readOtp(text: settings.link(for: text))
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    fileprivate func link(title: String) throws -> SecretString {
        if let only = export?.entries.first { return only.uri }
        return otpNamed(try settings.link(for: text), issuer: title, account: account.trimmed)
    }
}

struct RecoveryDraft: Equatable, Sendable {
    var service = ""
    /// Un code par ligne.
    var list: SecretString = ""

    init() {}

    init(_ codes: RecoveryCodes) {
        service = codes.service
        list = SecretString(codes.codes.map(\.code.value).joined(separator: "\n"))
    }

    var count: Int { (try? readRecoveryCodes(text: list).count) ?? 0 }

    /// Un code déjà coché le reste, où qu'il soit dans la nouvelle liste.
    func apply(to codes: inout RecoveryCodes, since original: RecoveryDraft) throws {
        if service != original.service { codes.service = service.trimmed }
        guard list != original.list else { return }
        let used = Dictionary(codes.codes.map { ($0.code, $0.usedAt) }, uniquingKeysWith: { $0 ?? $1 })
        codes.codes = try readRecoveryCodes(text: list).map { code in
            RecoveryCode(code: code.code, usedAt: used[code.code] ?? nil)
        }
    }
}

extension String {
    var trimmed: String { trimmingCharacters(in: .whitespacesAndNewlines) }
}

extension SecretString {
    var isBlank: Bool { value.trimmed.isEmpty }
}
