import Foundation

// Le partage par Brocolis, tel que les écrans d'envoi s'en servent. À appeler dans
// `VaultStore.change(.none)` : ni les contacts ni les conversations ne voyagent par iCloud. Ce qui est
// reçu est dans `Inbox.swift`.

/// Ce que l'on envoie.
enum ShareContent: Equatable, Sendable {
    case text(SecretString)
    /// Une entrée du coffre. Un document part comme un fichier.
    case item(UUID)
    /// Un fichier hors du coffre, déjà copié à portée de l'app.
    case file(URL, mime: String)
}

/// À qui.
enum ShareRecipient: Equatable, Sendable {
    case contact(UUID)
    /// Le paquet de clés qu'on vient de coller ou de scanner. Son propriétaire devient un contact, sous
    /// `name` s'il est neuf.
    case bundle(String, name: String)
}

/// Un message chiffré, et ce qu'il faut dire du destinataire.
struct SealedMessage: Equatable, Sendable {
    var token: String
    /// Le fichier chiffré qui l'accompagne, à envoyer aussi.
    var file: URL?
    var contact: ContactSummary
    /// L'empreinte du destinataire n'a jamais été comparée.
    var isUnverified: Bool
    /// Son paquet de clés est ancien : il pourrait ne plus savoir lire.
    var isBundleOld: Bool
}

extension KeyForgeSession {
    /// Les identités Brocolis en service de cet appareil : de quoi envoyer.
    func senders() throws -> [IdentitySummary] {
        try identities().filter { $0.identityType == .brocolis && $0.status == .active && $0.hasPrivateKey }
    }

    /// L'identité Brocolis en service de cet appareil.
    func currentIdentity() throws -> IdentitySummary? { try senders().first }

    /// L'identité Brocolis en service, créée à la première demande.
    func ensureIdentity() throws -> IdentitySummary {
        if let current = try currentIdentity() { return current }
        return try identity(id: createIdentity(name: "Mon identité", kind: .brocolis))
    }

    /// Le contact à qui appartient ce paquet de clés, ajouté sous `name` s'il est neuf ; un paquet
    /// renouvelé remplace l'ancien.
    func contact(forBundle bundle: String, name: String) throws -> UUID {
        let known = try readBundle(text: bundle)
        if let contact = known.contact {
            _ = try updateContactBundle(id: contact, bundle: bundle, change: .refuse)
            return contact
        }
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let fallback = known.identity == nil ? "Contact \(known.fingerprint.prefix(9))" : "Moi"
        return try addContact(name: name.isEmpty ? fallback : name, bundle: bundle)
    }

    /// Chiffre `content`. `sender` nul : l'identité en service, créée s'il le faut. `directory` reçoit le
    /// fichier chiffré, s'il y en a un.
    ///
    /// Un message autonome (`.standalone`) est le seul que KeyForge 1 et le site ouvrent.
    func seal(
        _ content: ShareContent, for recipient: ShareRecipient, from sender: UUID? = nil,
        delivery: MessageDelivery = .standalone, directory: URL
    ) throws -> SealedMessage {
        let from = try sender ?? ensureIdentity().id
        let to = switch recipient {
        case .contact(let id): id
        case .bundle(let text, let name): try contact(forBundle: text, name: name)
        }
        var file: URL?
        let sent: SentMessage
        switch content {
        case .text(let text):
            sent = try sendText(from: from, to: to, text: text, delivery: delivery)
        case .item(let id) where try itemSummary(id: id).kind == .document:
            let sealed = try sendDocument(from: from, to: to, item: id, directory: directory, delivery: delivery)
            (sent, file) = (sealed.message, sealed.path)
        case .item(let id):
            sent = try sendItem(from: from, to: to, item: id, delivery: delivery)
        case .file(let source, let mime):
            let sealed = try sendFile(
                from: from, to: to, file: source, mime: mime, directory: directory, delivery: delivery
            )
            (sent, file) = (sealed.message, sealed.path)
        }
        return SealedMessage(
            token: sent.token, file: file, contact: try contact(id: to), isUnverified: sent.recipientUnverified,
            isBundleOld: sent.bundleMayBeExpired
        )
    }

    /// Où ranger ce qui arrive : le premier coffre.
    func firstVault() throws -> UUID {
        guard let vault = try vaults().first else { throw KeyForgeError.locked }
        return vault.id
    }
}
