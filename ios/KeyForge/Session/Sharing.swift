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
    /// Les identités Brocolis en service de cet appareil : de quoi envoyer. Une identité expirée n'envoie plus.
    func senders() throws -> [IdentitySummary] { try ownDevices().filter { $0.state() == .inService } }

    /// L'identité Brocolis de cet appareil : en service, sinon expirée. Une autre n'est jamais créée à sa place
    /// sans le dire : les contacts ne la connaîtraient pas.
    func currentIdentity() throws -> IdentitySummary? { try senders().first ?? ownDevices().first }

    private func ownDevices() throws -> [IdentitySummary] {
        try identities().filter { $0.identityType == .brocolis && $0.isActive && $0.hasPrivateKey }
    }

    /// Une identité neuve et son échéance. Refusée, l'échéance ne laisse pas d'identité derrière elle.
    func createIdentity(name: String, kind: NewIdentityKind, expiresAt: Date?) throws -> UUID {
        let id = try createIdentity(name: name, kind: kind)
        guard let expiresAt else { return id }
        do {
            try setIdentityExpiry(id: id, expiresAt: expiresAt)
        } catch {
            try? deleteIdentity(id: id)
            throw error
        }
        return id
    }

    /// Les contacts avec qui cette identité garde une conversation, du plus récent au plus ancien. D'autres ont pu
    /// recevoir son paquet : un message autonome ne laisse pas de conversation, et les vieilles s'effacent.
    func correspondents(of identity: UUID) throws -> [ContactSummary] {
        let known = Dictionary(uniqueKeysWithValues: try contacts().map { ($0.id, $0) })
        var seen: Set<UUID> = []
        return try shareSessions().filter { $0.identity == identity }.compactMap(\.contact)
            .filter { seen.insert($0).inserted }.compactMap { known[$0] }.filter { $0.status != .revoked }
    }

    /// Le nom de chaque identité Brocolis, quand il y en a plusieurs à distinguer.
    func deviceNames() throws -> [UUID: String] {
        let devices = try identities().filter { $0.identityType == .brocolis }
        return devices.count > 1 ? Dictionary(uniqueKeysWithValues: devices.map { ($0.id, $0.name) }) : [:]
    }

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

    /// Les messages reçus qui attendent d'être rangés, dans le coffre ou encore à part.
    func messagesToFile() throws -> Int { try inbox().count + waitingMessages().count }

    /// Où ranger ce qui arrive : le premier coffre.
    func firstVault() throws -> UUID {
        guard let vault = try vaults().first else { throw KeyForgeError.locked }
        return vault.id
    }
}

extension [IdentitySummary] {
    /// Celle qui écrit à ce contact, tant qu'on n'en choisit pas une autre : celle de leur dernière conversation,
    /// la seule qu'il connaisse peut-être. `sessions` : de la plus récente à la plus ancienne.
    func sender(to contact: UUID?, sessions: [ShareSessionSummary]) -> UUID? {
        let last = sessions.first { session in
            contact != nil && session.contact == contact && contains { $0.id == session.identity }
        }
        return last?.identity ?? first?.id
    }
}
