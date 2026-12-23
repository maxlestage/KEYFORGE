import Foundation

// Un message reçu ne s'ouvre qu'une fois : le cœur le marque lu en même temps qu'il en rend le contenu.
// Ce contenu entre donc aussitôt dans le coffre, dans le même travail de la file : ni un verrouillage, ni
// une app fermée ne le perd. Il attend parmi les archives, dans un dossier à part, hors du remplissage
// automatique : un inconnu ne doit pas pouvoir y glisser un identifiant pour votre banque. L'utilisateur
// le range ensuite, ou le supprime.

/// Le dossier des messages reçus, pas encore rangés.
enum Inbox {
    static let folder = "Messages reçus"
    /// Le champ, masqué, qui dit d'où vient l'entrée. Il part quand elle est rangée.
    static let label = "Réception KeyForge"
    static let query = ItemQuery(filter: ItemFilter(state: .archived, folder: folder), sort: .created)
}

/// D'où vient une entrée reçue, et quand.
struct InboxOrigin: Codable, Equatable, Sendable {
    /// La description d'un fichier reçu : de quoi l'ouvrir, une fois le fichier chiffré à portée.
    struct File: Codable, Equatable, Sendable {
        var blob: UUID
        var key: Data
        var fileName: String
        var mime: String
        var size: UInt64
        var sha256: String

        init(_ file: SharedFile) {
            (blob, key, fileName) = (file.blob, file.key.value, file.fileName)
            (mime, size, sha256) = (file.mime, file.size, file.sha256)
        }

        var shared: SharedFile {
            SharedFile(blob: blob, key: SecretBytes(key), fileName: fileName, mime: mime, size: size, sha256: sha256)
        }

        /// Le nom sous lequel l'expéditeur a envoyé le fichier chiffré.
        var blobName: String { "\(blob.uuidString.lowercased()).kfb" }
    }

    var receivedAt: Date
    /// La clé d'échange de l'expéditeur.
    var sender: String
    var isMine = false
    /// Le contact qui avait cette clé, et l'empreinte qu'il avait alors.
    var contact: UUID?
    var fingerprint: String?
    var isText = false
    var file: File?
}

/// Ce que l'on sait de l'expéditeur, au moment où on le demande.
enum InboxSender: Equatable, Sendable {
    case myself
    case verified(ContactSummary)
    case unverified(ContactSummary)
    /// Révoqué depuis.
    case revoked(ContactSummary)
    case unknown

    var isTrusted: Bool {
        switch self {
        case .myself, .verified: true
        case .unverified, .revoked, .unknown: false
        }
    }

    var label: String {
        switch self {
        case .myself: "De vous-même"
        case .verified(let contact): "De \(contact.name), empreinte vérifiée"
        case .unverified(let contact): "De \(contact.name), empreinte jamais comparée"
        case .revoked(let contact): "De \(contact.name), révoqué depuis"
        case .unknown: "Expéditeur inconnu"
        }
    }
}

/// Ce qu'a donné un texte collé.
struct Reception: Equatable, Sendable {
    /// Un message ouvert que le coffre a refusé. Il ne vit plus que dans la mémoire de l'écran.
    struct Loose: Equatable, Identifiable, Sendable {
        var item: Item
        var problem: String
        var id: UUID { item.id }
    }

    /// Les entrées neuves, dans l'ordre des messages.
    var kept: [UUID] = []
    var loose: [Loose] = []
    var refused: [String] = []
}

extension Item {
    /// Ce qu'il faut savoir d'une entrée reçue. `nil` : elle n'attend pas d'être rangée.
    var origin: InboxOrigin? {
        guard let field = fields.first(where: { $0.label == Inbox.label }) else { return nil }
        return try? JSONDecoder().decode(InboxOrigin.self, from: Data(field.value.value.utf8))
    }

    /// Remplace l'origine, ou l'enlève.
    mutating func setOrigin(_ origin: InboxOrigin?) {
        fields.removeAll { $0.label == Inbox.label }
        guard let origin, let json = try? JSONEncoder().encode(origin) else { return }
        fields.append(CustomField(label: Inbox.label, value: SecretString(String(decoding: json, as: UTF8.self))))
    }

    /// Un message ouvert, prêt à entrer dans le coffre.
    init(_ message: ReceivedMessage, from contact: ContactSummary?, vault: UUID, at date: Date) {
        let sender = message.sender.exchangeFingerprint
        var origin = InboxOrigin(
            receivedAt: date, sender: sender, isMine: message.sender.trust == .myself,
            contact: contact?.id, fingerprint: contact?.fingerprint
        )
        let from = origin.isMine ? "Reçu de vous-même" : contact.map { "Reçu de \($0.name)" } ?? "Reçu · \(sender.prefix(9))"
        let note = SecretString("Reçu chiffré en post-quantique (Brocolis v4) de la clé \(sender).")
        switch message.content {
        case .text(let text):
            origin.isText = true
            self = newItem(vault: vault, title: from, payload: .secureNote(SecureNote(content: text)))
            notes = note
        case .item(let shared):
            self = newItem(vault: vault, title: shared.title, payload: shared.payload)
            (notes, fields) = (shared.notes, shared.fieldsFromSender)
        case .file(let file):
            origin.file = InboxOrigin.File(file)
            self = newItem(vault: vault, title: file.fileName, payload: .secureNote(SecureNote(
                content: "Un fichier reçu, à ranger depuis Partage, Recevoir, avec le fichier chiffré qui l'accompagne."
            )))
            notes = note
        }
        folder = Inbox.folder
        archived = true
        setOrigin(origin)
    }
}

private extension SharedItem {
    /// Un champ au nom de celui de KeyForge, écrit par l'expéditeur, mentirait sur lui.
    var fieldsFromSender: [CustomField] { fields.filter { $0.label != Inbox.label } }
}

extension KeyForgeSession {
    /// Ouvre les messages d'un texte collé, et range aussitôt ce qu'ils contiennent parmi les messages
    /// reçus. À appeler dans `VaultStore.change(.entries)`.
    func openMessages(_ text: String, at date: Date = Date()) throws -> Reception {
        let home = try firstVault()
        // Lus avant : une fois un message ouvert, rien ne doit plus pouvoir échouer.
        let known = Dictionary(uniqueKeysWithValues: try contacts().map { ($0.id, $0) })
        var reception = Reception()
        for result in try receive(text: text) {
            switch result {
            case .refused(let failure):
                reception.refused.append(failure.message)
            case .opened(let message):
                var contact: ContactSummary?
                switch message.sender.trust {
                case .verified(let id), .unverified(let id): contact = known[id]
                case .unknown, .myself: break
                }
                let item = Item(message, from: contact, vault: home, at: date)
                do {
                    reception.kept.append(try hold(item, message))
                } catch {
                    reception.loose.append(Reception.Loose(item: item, problem: error.localizedDescription))
                }
            }
        }
        return reception
    }

    private func hold(_ item: Item, _ message: ReceivedMessage) throws -> UUID {
        do {
            _ = try saveItem(item: item)
            return item.id
        } catch {
            // `saveItem` est plus exigeant qu'`acceptItem` : un code de validation qu'il ne sait pas lire,
            // un champ de trop. L'entrée reçue est alors gardée telle quelle.
            guard case .item(var shared) = message.content else { throw error }
            shared.fields = shared.fieldsFromSender
            let id = try acceptItem(item: shared, vault: item.vault)
            _ = try setArchived(ids: [id], archived: true)
            _ = try setFolder(ids: [id], folder: Inbox.folder)
            return id
        }
    }

    /// Les messages reçus qui attendent, du plus récent au plus ancien.
    func inbox() throws -> [ItemSummary] { try items(query: Inbox.query) }

    /// Qui a envoyé cette entrée, d'après les contacts d'aujourd'hui.
    func sender(of origin: InboxOrigin) throws -> InboxSender {
        if origin.isMine { return .myself }
        // Le contact a pu changer d'identité depuis : ce n'est alors plus lui qui a écrit.
        guard let contact = try contacts().first(where: { $0.id == origin.contact && $0.fingerprint == origin.fingerprint })
        else { return .unknown }
        return switch contact.status {
        case .verified: .verified(contact)
        case .unverified: .unverified(contact)
        case .revoked: .revoked(contact)
        }
    }

    /// Range un message reçu parmi les entrées en usage. `asPassword` : un texte devient le mot de passe
    /// d'un identifiant ; sinon, il reste une note.
    func keep(_ id: UUID, title: String, vault: UUID, asPassword: Bool = false) throws {
        var item = try item(id: id)
        let origin = item.origin
        if asPassword, origin?.isText == true, case .secureNote(let note) = item.payload {
            item.payload = .login(Login(password: note.content))
        }
        let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        if !title.isEmpty { item.title = title }
        item.vault = vault
        (item.folder, item.archived) = ("", false)
        item.setOrigin(nil)
        _ = try saveItem(item: item)
    }

    /// Range un fichier reçu : `blob` est le fichier chiffré qui accompagnait le message. Rend l'entrée du
    /// document.
    func keepFile(_ id: UUID, blob: URL, vault: UUID) throws -> UUID {
        guard let file = try item(id: id).origin?.file else { throw InboxError.notAFile }
        let document = try acceptFile(file: file.shared, blob: blob, vault: vault)
        // Le document est là : sa description n'a plus d'utilité. Restée, elle ne ferait que le proposer encore.
        _ = try? purge(ids: [id])
        return document
    }

    /// L'expéditeur de messages encore à ranger vient de rejoindre les contacts, ou de changer de paquet.
    func recognize(_ contact: UUID, bundle: String) throws {
        let key = try readBundle(text: bundle).exchangeFingerprint
        let fingerprint = try self.contact(id: contact).fingerprint
        for summary in try inbox() {
            var item = try item(id: summary.id)
            guard var origin = item.origin, origin.sender == key, origin.contact != contact || origin.fingerprint != fingerprint
            else { continue }
            (origin.contact, origin.fingerprint) = (contact, fingerprint)
            item.setOrigin(origin)
            _ = try saveItem(item: item)
        }
    }
}

enum InboxError: LocalizedError {
    case notAFile

    var errorDescription: String? { "Ce message n'annonce pas de fichier." }
}
