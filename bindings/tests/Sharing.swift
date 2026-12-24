import Foundation

@Sendable func sharing(_ workspace: Workspace) throws {
    let ada = try workspace.session("ada"), bob = try workspace.session("bob")
    let adaId = try ada.createIdentity(name: "Ada", kind: .brocolis)
    let bobId = try bob.createIdentity(name: "Bob", kind: .brocolis)
    let bobAtAda = try ada.addContact(name: "Bob", bundle: try bob.identityPublicKey(id: bobId))
    try fails(.fingerprintMismatch) { try ada.verifyContact(id: bobAtAda, comparedFingerprint: "0000-0000-0000-0000") }
    try ada.verifyContact(id: bobAtAda, comparedFingerprint: try bob.identity(id: bobId).fingerprint)
    try equal(try ada.contact(id: bobAtAda).status, .verified)

    // Un premier message, d'une inconnue.
    let sent = try ada.sendText(from: adaId, to: bobAtAda, text: "bonjour 🥦", delivery: .conversation)
    try check(!sent.recipientUnverified && !sent.token.contains("bonjour"))
    guard case .opened(let message) = try some(try bob.receive(text: "Voici : \(sent.token)").first) else {
        throw CheckFailed(message: "message refusé")
    }
    try equal(message.content, .text("bonjour 🥦"))
    try equal(message.sender.trust, .unknown)
    try equal(message.identity, bobId)
    guard case .refused(let replay) = try some(try bob.receive(text: sent.token).first) else {
        throw CheckFailed(message: "rejeu accepté")
    }
    try equal(replay.code, .replay)

    // Son contenu attend dans le coffre, même si l'app se ferme, jusqu'à ce qu'il soit rangé.
    let waiting = try some(try bob.waitingMessages().first)
    try equal(waiting.id, try some(message.waiting))
    try equal(waiting.content, .text)
    try equal(waiting.sender, message.sender)
    try check(waiting.expiresAt > waiting.receivedAt && !"\(waiting)".contains("bonjour"))
    try equal(try bob.waitingMessage(id: waiting.id), message)
    try bob.settleMessage(id: waiting.id)
    try check(try bob.waitingMessages().isEmpty)
    try fails(.notFound) { try bob.waitingMessage(id: waiting.id) }
    try fails(.invalid) { try bob.receive(text: "rien ici") }

    // Une entrée, une fois Ada connue.
    let bundle = try bob.readBundle(text: try ada.identityShareText(id: adaId))
    try equal(bundle.exchangeFingerprint, message.sender.exchangeFingerprint)
    let adaAtBob = try bob.addContact(name: "Ada", bundle: try ada.identityPublicKey(id: adaId))
    try equal(try bob.contact(id: adaAtBob).exchangeFingerprint, bundle.exchangeFingerprint)
    let item = try ada.add("Wi-Fi", Login(username: "invité", password: "ouvre-toi"))
    let shared = try ada.sendItem(from: adaId, to: bobAtAda, item: item, delivery: .conversation)
    guard case .opened(let second) = try some(try bob.receive(text: shared.token).first),
        case .item(let received) = second.content
    else { throw CheckFailed(message: "entrée refusée") }
    try equal(second.sender.trust, .unverified(adaAtBob))
    let accepted = try bob.acceptItem(item: received, vault: try bob.home())
    try equal(try bob.login(accepted).password, "ouvre-toi")
    let quiet = try bob.acceptItem(item: received, vault: try bob.home(), archived: true)
    try check(try bob.itemSummary(id: quiet).archived && !bob.itemSummary(id: accepted).archived)
    try equal(try bob.waitingMessages().map(\.content), [.item(title: "Wi-Fi", kind: .login)])

    // Un fichier : le message d'un côté, le chiffré de l'autre.
    let file = try workspace.write("photo.bin", String(repeating: "octets ", count: 40_000))
    let outgoing = try ada.sendFile(
        from: adaId, to: bobAtAda, file: file, mime: "application/octet-stream", directory: workspace.folder,
        delivery: .standalone)
    guard case .opened(let third) = try some(try bob.receive(text: outgoing.message.token).first),
        case .file(let description) = third.content
    else { throw CheckFailed(message: "fichier refusé") }
    try equal(description.fileName, "photo.bin")
    guard case .file(let name, _, _, let blobName) = try some(try bob.waitingMessages().first).content else {
        throw CheckFailed(message: "le fichier n'attend pas")
    }
    try equal(name, "photo.bin")
    try equal(blobName, outgoing.path.lastPathComponent)
    let document = try bob.acceptFile(file: description, blob: outgoing.path, vault: try bob.home())
    try equal(try Data(contentsOf: try bob.exportDocument(id: document)), try Data(contentsOf: file))
    let clear = workspace.file("reçu.bin")
    try bob.exportReceivedFile(file: description, blob: outgoing.path, destination: clear)
    try equal(try Data(contentsOf: clear), try Data(contentsOf: file))

    // Révoquée, Ada n'est plus lue.
    try bob.revokeContact(id: adaAtBob)
    let late = try ada.sendText(from: adaId, to: bobAtAda, text: "encore", delivery: .conversation)
    guard case .refused(let revoked) = try some(try bob.receive(text: late.token).first) else {
        throw CheckFailed(message: "contact révoqué accepté")
    }
    try equal(revoked.code, .notUsable)
    try check(try bob.shareSessions().count > 0)
}

@Sendable func identities(_ workspace: Workspace) throws {
    let session = try workspace.session()
    let ssh = try session.createIdentity(name: "Mac", kind: .ssh(.ed25519))
    try check(try session.identityPublicKey(id: ssh).hasPrefix("ssh-ed25519 "))
    let fingerprint = try session.identity(id: ssh).fingerprint
    try session.renameIdentity(id: ssh, name: "Mac de bureau")
    try equal(try session.identity(id: ssh).name, "Mac de bureau")
    try equal(try session.identity(id: ssh).fingerprint, fingerprint)
    try fails(.invalid) { try session.renameIdentity(id: ssh, name: " ") }
    let pem = try session.exportIdentityPrivateKey(id: ssh, passphrase: "une phrase")
    let other = try workspace.session("autre")
    try fails(.passphraseRequired) { try other.importSshIdentity(name: "Mac", privateKey: pem, passphrase: nil) }
    try fails(.wrongPassphrase) { try other.importSshIdentity(name: "Mac", privateKey: pem, passphrase: "fausse") }
    let imported = try other.importSshIdentity(name: "Mac", privateKey: pem, passphrase: "une phrase")
    try equal(try other.identity(id: imported).fingerprint, try session.identity(id: ssh).fingerprint)

    let signer = try session.createIdentity(name: "Moi", kind: .signing)
    let signature = try session.signText(id: signer, text: "contrat")
    let verified = try session.verifyText(text: "contrat", signature: signature)
    try equal(verified.identity?.id, signer)
    try equal(verified.fingerprint, try signingKeyFingerprint(publicKey: try session.identityPublicKey(id: signer)))
    try fails(.damaged) { try session.verifyText(text: "Contrat", signature: signature) }
    let next = try session.renewIdentity(id: signer)
    guard case .rotated(_, let by) = try session.identity(id: signer).status else {
        throw CheckFailed(message: "identité remplacée")
    }
    try equal(by, next)
    try session.revokeIdentity(id: next, reason: "essai")
    try fails(.notUsable) { try session.signText(id: next, text: "x") }
}
