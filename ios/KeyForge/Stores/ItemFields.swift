import Foundation

// Ce que la fiche montre d'une entrée, quel que soit son type : aucun n'est passé sous silence, même
// ceux que l'app ne sait pas encore modifier.

/// Une ligne de la fiche.
struct ItemField: Equatable, Identifiable {
    enum Kind: Equatable {
        case text
        /// Masqué jusqu'à ce qu'on le demande.
        case secret
        /// Un secret, avec sa solidité.
        case password
        /// Le code de validation du moment, demandé au cœur.
        case code
    }

    var id = 0
    var label: String
    var symbol: String
    var kind = Kind.text
    /// Vide pour `code`.
    var value: SecretString
    /// Un texte libre, montré sans attendre mais peut-être confidentiel : il se copie comme un secret.
    var isPersonal = false

    /// Une empreinte, une clé publique ou un certificat : se compare à l'œil, caractère par caractère.
    var isCode: Bool { ["touchid", "key.horizontal.fill", "checkmark.seal.fill"].contains(symbol) }
}

extension Item {
    /// `identity` : celle à laquelle l'entrée renvoie, si elle est sur cet appareil. `project` : le nom du
    /// projet d'une clé d'API. `withContent` : faux quand une carte à part montre ce qui est propre au type.
    func displayFields(
        identity: IdentitySummary? = nil, project: String? = nil, withContent: Bool = true
    ) -> [ItemField] {
        var fields: [ItemField] = []
        func add(_ label: String, _ symbol: String, _ value: SecretString, _ kind: ItemField.Kind = .text) {
            guard !value.isEmpty || kind == .code else { return }
            fields.append(ItemField(id: fields.count, label: label, symbol: symbol, kind: kind, value: value))
        }
        func add(_ label: String, _ symbol: String, _ value: String) { add(label, symbol, SecretString(value)) }
        func add(_ label: String, _ date: Date?) {
            if let date { add(label, "calendar", date.formatted(date: .long, time: .omitted)) }
        }
        /// Le code, puis ses réglages : un code refusé par le site vient souvent d'eux.
        func addCode(_ text: SecretString) {
            add("Code de validation", "clock.badge.checkmark.fill", "", .code)
            add("Réglages du code", "slider.horizontal.3", (try? readOtp(text: text))?.summary ?? "")
        }

        switch payload {
        case _ where !withContent:
            break
        case .login(let login):
            add("Identifiant", "person.fill", login.username)
            add("Mot de passe", "key.fill", login.password, .password)
            if let otp = login.otp, !otp.isEmpty { addCode(otp) }
            for url in login.urls { add("Site web", "globe", url) }
        case .secureNote(let note):
            add("Contenu", "note.text", note.content, .secret)
        case .apiSecret(let secret):
            add("Nom", "curlybraces", secret.name)
            add("Valeur", "key.fill", secret.value, .secret)
            add("Service", "server.rack", secret.service)
            add("Projet", "folder.fill", project ?? "")
            add("Environnement", "square.stack.3d.up.fill", secret.environment)
            add("Renouvelé le", secret.rotatedAt)
            if let days = secret.rotateEveryDays {
                add("À renouveler", "arrow.triangle.2.circlepath", "Tous les \(days) jours")
            }
        case .sshKey(let key):
            add("Algorithme", "function", key.algorithm)
            add("Empreinte", "touchid", key.fingerprint)
            add("Clé publique", "key.horizontal.fill", key.publicKey)
            add("Clé privée", "key.fill", key.privateKey, .secret)
            add("Phrase de la clé", "text.quote", key.passphrase, .secret)
        case .certificate(let certificate):
            add("Sujet", "person.text.rectangle.fill", certificate.subject)
            add("Émetteur", "building.columns.fill", certificate.issuer)
            add("Empreinte", "touchid", certificate.fingerprint)
            add("Valable à partir du", certificate.notBefore)
            add("Expire le", certificate.notAfter)
            add("Certificat", "checkmark.seal.fill", certificate.pem)
            add("Clé privée", "key.fill", certificate.privateKey, .secret)
        case .otp(let otp):
            let details = try? readOtp(text: otp.uri)
            add("Service", "building.2.fill", details?.issuer ?? "")
            add("Compte", "person.fill", details?.account ?? "")
            addCode(otp.uri)
        case .recovery(let recovery):
            add("Service", "building.2.fill", recovery.service)
            for (index, code) in recovery.codes.enumerated() {
                let used = code.usedAt.map { ", utilisé le \($0.formatted(date: .long, time: .omitted))" } ?? ""
                add("Code \(index + 1)\(used)", "lifepreserver.fill", code.code, .secret)
            }
        case .identity(let reference):
            add("Identité", "person.text.rectangle.fill", identity?.name ?? "Absente de cet appareil")
            add("Empreinte", "touchid", identity?.fingerprint ?? "")
            if identity == nil { add("Identifiant", "number", reference.identity.uuidString) }
        case .document(let document):
            add("Fichier", "doc.fill", document.fileName)
            add("Type", "tag.fill", document.mime)
            add("Taille", "internaldrive.fill", Int64(clamping: document.size).formatted(.byteCount(style: .file)))
        case .payment(let card):
            add("Titulaire", "person.fill", card.holder)
            add("Numéro", "creditcard.fill", card.number, .secret)
            if card.expiryMonth > 0 {
                add("Expire fin", "calendar", String(format: "%02d/%d", Int(card.expiryMonth), Int(card.expiryYear)))
            }
            add("Cryptogramme", "lock.fill", card.securityCode, .secret)
            add("Code secret", "number.square.fill", card.pin, .secret)
        case .passkey(let passkey):
            add("Site", "globe", passkey.relyingParty)
            add("Compte", "person.fill", passkey.username)
        }

        // D'où vient une entrée reçue : l'écran Recevoir le dit autrement.
        let count = fields.count
        for field in self.fields where field.label != Inbox.label {
            add(field.label, "text.alignleft", field.value, field.hidden ? .secret : .text)
        }
        add("Notes", "note.text", notes)
        for index in count..<fields.count { fields[index].isPersonal = true }
        add("Étiquettes", "tag.fill", tags.joined(separator: ", "))
        add("Dossier", "folder.fill", folder)
        add("Échéance", expiresAt)
        return fields
    }
}

extension Item {
    /// Son code de validation, en un lien complet que n'importe quelle app sait lire. `nil` : elle n'en a pas,
    /// il est à compteur, et deux copies ne donneraient bientôt plus les mêmes codes, ou c'est un code de Steam,
    /// que les autres apps liraient de travers.
    var codeLink: SecretString? {
        let (text, account): (SecretString, String) = switch payload {
        case .login(let login): (login.otp ?? "", login.username)
        case .otp(let otp): (otp.uri, "")
        default: ("", "")
        }
        guard !text.isBlank, let code = try? readOtp(text: text), code.period != nil, code.digits >= 6 else { return nil }
        return otpNamed(code.uri, issuer: title, account: account)
    }
}

extension ItemKind {
    /// Pour la barre de titre d'un éditeur, entre ses deux boutons.
    var shortLabel: String {
        switch self {
        case .otp: "Code 2FA"
        case .recovery: "Secours"
        case .payment: "Carte"
        default: label
        }
    }

    var label: String {
        switch self {
        case .login: "Identifiant"
        case .secureNote: "Note"
        case .apiSecret: "Clé d'API"
        case .sshKey: "Clé SSH"
        case .certificate: "Certificat"
        case .otp: "Code de validation"
        case .recovery: "Codes de secours"
        case .identity: "Identité"
        case .document: "Document"
        case .payment: "Carte de paiement"
        case .passkey: "Passkey"
        }
    }

    var symbol: String {
        switch self {
        case .login: "key.fill"
        case .secureNote: "note.text"
        case .apiSecret: "curlybraces"
        case .sshKey: "terminal.fill"
        case .certificate: "checkmark.seal.fill"
        case .otp: "clock.badge.checkmark.fill"
        case .recovery: "lifepreserver.fill"
        case .identity: "person.text.rectangle.fill"
        case .document: "doc.fill"
        case .payment: "creditcard.fill"
        case .passkey: "person.badge.key.fill"
        }
    }
}

extension Payload {
    var kind: ItemKind {
        switch self {
        case .login: .login
        case .secureNote: .secureNote
        case .apiSecret: .apiSecret
        case .sshKey: .sshKey
        case .certificate: .certificate
        case .otp: .otp
        case .recovery: .recovery
        case .identity: .identity
        case .document: .document
        case .payment: .payment
        case .passkey: .passkey
        }
    }
}

extension String {
    /// Une clé ou une empreinte, qui passe à la ligne n'importe où : iOS y ajouterait sinon un tiret de
    /// coupure, qu'elle n'a pas. À afficher seulement, jamais à copier.
    var breakable: String { map(String.init).joined(separator: "\u{200B}") }

    /// Une phrase de passe : trois mots ordinaires au moins, collés par autre chose que des lettres.
    var looksLikeWords: Bool {
        let words = split { !$0.isLetter }
        return words.count >= 3 && words.allSatisfy { (3...12).contains($0.count) }
    }

    /// Un long texte à afficher : ses mots démesurés, une clé ou une adresse, passent à la ligne sans tiret.
    var withBreakableKeys: String {
        guard contains(where: \.isWhitespace) else { return breakable }
        var result = "", word = ""
        func close() {
            result += word.count > 20 ? word.breakable : word
            word = ""
        }
        for character in self {
            if character.isWhitespace { close(); result.append(character) } else { word.append(character) }
        }
        close()
        return result
    }
}
