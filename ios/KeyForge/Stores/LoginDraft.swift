import Foundation

/// Ce que l'éditeur d'identifiant montre et change.
///
/// L'éditeur ne garde pas l'entrée : pendant la saisie, un autre appareil ou l'extension a pu la
/// modifier. À l'enregistrement, seuls les champs réellement changés sont reportés sur l'entrée relue
/// à l'instant ; étiquettes, champs libres et tout ce que l'éditeur ne montre pas restent en place.
struct LoginDraft: Equatable, Sendable {
    var title = ""
    var username = ""
    var password: SecretString = ""
    /// Les sites, un par ligne de saisie. Il en reste toujours une, peut-être vide.
    var urls = [""]
    /// Un lien `otpauth://`, ou la clé secrète que le site affiche.
    var otp: SecretString = ""
    var notes: SecretString = ""
    var isFavorite = false

    /// `nil` : cette entrée n'est pas un identifiant, l'éditeur ne sait pas la modifier.
    init?(_ item: Item) {
        guard case .login(let login) = item.payload else { return nil }
        title = item.title
        username = login.username
        password = login.password
        urls = login.urls.isEmpty ? [""] : login.urls
        otp = login.otp ?? ""
        notes = item.notes
        isFavorite = item.favorite
    }

    init(title: String = "", username: String = "", password: SecretString = "", otp: SecretString = "") {
        self.title = title
        self.username = username
        self.password = password
        self.otp = otp
    }

    /// Une entrée neuve, avec un mot de passe déjà forgé.
    static func forged() -> LoginDraft {
        LoginDraft(password: newPassword())
    }

    /// Vingt caractères de toutes les familles.
    static func newPassword() -> SecretString {
        (try? forgeSecret(recipe: PasswordOptions().recipe).value) ?? ""
    }

    /// Prend le QR code scanné : un lien, ou l'export d'un seul code de Google Authenticator.
    mutating func takeCode(_ text: SecretString) {
        let export = isOtpExport(text: text) ? try? readOtpExport(text: text) : nil
        otp = export?.entries.count == 1 ? export?.entries.first?.uri ?? text : text
    }

    // MARK: Contrôler

    var hasCode: Bool { !otp.value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    /// Le générateur de codes saisi. `nil` : absent ou illisible.
    var code: OtpDetails? { hasCode ? try? readOtp(text: otp) : nil }

    /// Pourquoi le code saisi est refusé. Celui qui était déjà là est gardé, même illisible.
    func codeProblem(since original: LoginDraft) -> String? {
        guard hasCode, otp != original.otp else { return nil }
        if isOtpExport(text: otp) {
            return "Ce QR code exporte plusieurs codes à la fois. Exportez celui de ce compte seul."
        }
        do {
            _ = try readOtp(text: otp)
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    /// Un titre, et un mot de passe ou un code.
    func canBeSaved(since original: LoginDraft) -> Bool {
        !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !(password.isEmpty && !hasCode) && codeProblem(since: original) == nil
    }

    // MARK: Enregistrer

    /// Reporte sur `item`, relue à l'instant, ce qui a changé depuis `original`. Faux si ce n'est plus
    /// un identifiant : elle n'est pas touchée.
    func apply(to item: inout Item, since original: LoginDraft) -> Bool {
        guard case .login(var login) = item.payload else { return false }
        if title != original.title { item.title = title.trimmingCharacters(in: .whitespacesAndNewlines) }
        if username != original.username { login.username = username }
        if password != original.password { login.password = password }
        if urls != original.urls { login.urls = sites }
        if otp != original.otp { login.otp = namedCode }
        if notes != original.notes { item.notes = notes }
        if isFavorite != original.isFavorite { item.favorite = isFavorite }
        item.payload = .login(login)
        return true
    }

    /// Le contenu d'une entrée neuve.
    var payload: Payload {
        .login(Login(username: username, password: password, urls: sites, otp: namedCode))
    }

    private var sites: [String] {
        urls.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
    }

    private var namedCode: SecretString? {
        guard hasCode else { return nil }
        return otpNamed(
            otp, issuer: title.trimmingCharacters(in: .whitespacesAndNewlines), account: username
        )
    }
}

/// Un code de validation, au nom de l'entrée quand il n'en porte aucun : ailleurs, il se reconnaît
/// encore.
func otpNamed(_ text: SecretString, issuer: String, account: String) -> SecretString {
    guard let code = try? readOtp(text: text), code.issuer.isEmpty, code.account.isEmpty,
          var link = URLComponents(string: code.uri.value)
    else { return text }
    link.path = "/" + issuer + ":" + account
    link.queryItems = (link.queryItems ?? []) + [URLQueryItem(name: "issuer", value: issuer)]
    return link.string.map { SecretString($0) } ?? text
}
