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
    /// Les réglages d'une clé secrète seule.
    var codeSettings = CodeSettings()
    var notes: SecretString = ""
    var isFavorite = false
    /// Les réglages du mot de passe d'une entrée neuve, s'il vient d'être forgé.
    private(set) var forgedWith: PasswordOptions?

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
    static func forged(_ options: PasswordOptions = PasswordOptions()) -> LoginDraft {
        guard let password = newPassword(options) else { return LoginDraft() }
        var draft = LoginDraft(password: password)
        draft.forgedWith = options
        return draft
    }

    /// `nil` : le cœur refuse ces réglages.
    static func newPassword(_ options: PasswordOptions) -> SecretString? {
        try? forgeSecret(recipe: options.recipe).value
    }

    /// Prend le QR code scanné : un lien, ou l'export d'un seul code de Google Authenticator.
    mutating func takeCode(_ text: SecretString) {
        let export = isOtpExport(text: text) ? try? readOtpExport(text: text) : nil
        otp = export?.entries.count == 1 ? export?.entries.first?.uri ?? text : text
        codeSettings = CodeSettings()
    }

    // MARK: Contrôler

    var hasCode: Bool { !otp.value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    /// Le lien ou la clé à ranger, avec ses réglages. Refusés, ils ne comptent pas : `codeProblem` le dit.
    var codeLink: SecretString { (try? codeSettings.link(for: otp)) ?? otp }

    /// Le générateur de codes saisi. `nil` : absent ou illisible.
    var code: OtpDetails? { hasCode ? try? readOtp(text: codeLink) : nil }

    private func hasSameCode(as other: LoginDraft) -> Bool {
        otp == other.otp && codeSettings == other.codeSettings
    }

    /// Pourquoi le code saisi est refusé. Celui qui était déjà là est gardé, même illisible.
    func codeProblem(since original: LoginDraft) -> String? {
        guard hasCode, !hasSameCode(as: original) else { return nil }
        if isOtpExport(text: otp) {
            return "Ce QR code exporte plusieurs codes à la fois. Exportez celui de ce compte seul."
        }
        do {
            _ = try readOtp(text: codeSettings.link(for: otp))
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
        if !hasSameCode(as: original) { login.otp = namedCode }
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
            codeLink, issuer: title.trimmingCharacters(in: .whitespacesAndNewlines), account: username
        )
    }
}

/// Les tirages d'un éditeur d'identifiant : leurs réglages, et de quoi revenir au mot de passe d'avant.
struct PasswordForge: Equatable, Sendable {
    /// Ceux du générateur, au départ. Les changer ici ne change rien là-bas.
    var options: PasswordOptions
    /// Le dernier mot de passe tiré avec ces réglages.
    private(set) var drawn: SecretString?
    /// Celui qu'un tirage a remplacé.
    private(set) var previous: SecretString?

    init(_ draft: LoginDraft) {
        options = draft.forgedWith ?? .saved
        drawn = draft.forgedWith == nil ? nil : draft.password
    }

    /// Remplace `password`, et le garde s'il ne venait pas d'ici. Réglages refusés : il reste en place.
    mutating func draw(replacing password: inout SecretString) {
        guard let new = LoginDraft.newPassword(options) else { return drawn = nil }
        if !password.isEmpty, password != drawn { previous = password }
        (password, drawn) = (new, new)
    }

    func canRestore(over password: SecretString) -> Bool { previous != nil && previous != password }

    /// Échange les deux : celui qui était là peut revenir aussi.
    mutating func restore(over password: inout SecretString) {
        guard let old = previous else { return }
        previous = password.isEmpty ? nil : password
        password = old
    }

    /// Ce dont `password` est fait. `nil` : il a été saisi, ou était déjà là.
    func summary(of password: SecretString) -> String? {
        password == drawn ? options.summary(length: password.value.count) : nil
    }
}

extension PasswordOptions {
    /// Les derniers réglages choisis dans le générateur.
    static var saved: PasswordOptions {
        UserDefaults.standard.data(forKey: AppSettings.Keys.passwordOptions)
            .flatMap { try? JSONDecoder().decode(PasswordOptions.self, from: $0) } ?? PasswordOptions()
    }

    /// « 20 caractères, majuscules, minuscules, chiffres et symboles. »
    func summary(length: Int) -> String {
        var families = [
            uppercase ? "majuscules" : nil, lowercase ? "minuscules" : nil,
            digits ? "chiffres" : nil, symbols ? "symboles" : nil,
        ].compactMap { $0 }
        // Sans aucune famille, le cœur prend les minuscules.
        let last = families.popLast() ?? "minuscules, faute d'autre choix"
        let list = families.isEmpty ? last : families.joined(separator: ", ") + " et " + last
        return "\(length) caractères, \(list)\(excludeAmbiguous ? ", sans les caractères ambigus" : "")."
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
