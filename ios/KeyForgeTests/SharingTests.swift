import XCTest
@testable import KeyForge

/// Le partage et les identités, tels que leurs écrans s'en servent : le vrai cœur, deux appareils.
final class SharingTests: XCTestCase {
    /// Un appareil ouvert, son identité et son paquet de clés.
    private struct Peer {
        let device: FakeDevice
        let keeper: VaultKeeper
        let identity: IdentitySummary
        let bundle: String
    }

    private func peer() throws -> Peer {
        let device = try FakeDevice(self), keeper = device.launch()
        try keeper.open(.create, with: .none)
        let (identity, bundle) = try keeper.use(.none) { session in
            let identity = try session.ensureIdentity()
            return (identity, try session.identityPublicKey(id: identity.id))
        }
        return Peer(device: device, keeper: keeper, identity: identity, bundle: bundle)
    }

    private func folder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        return folder
    }

    private func seal(
        _ content: ShareContent, _ from: Peer, _ recipient: ShareRecipient, delivery: MessageDelivery = .standalone
    ) throws -> SealedMessage {
        let folder = try folder()
        return try from.keeper.use(.none) { try $0.seal(content, for: recipient, delivery: delivery, directory: folder) }
    }

    // MARK: Envoyer

    func testSealForAPastedBundle() throws {
        let phone = try peer(), tablet = try peer()
        try tablet.keeper.use(.none) { XCTAssertEqual(try $0.ensureIdentity().id, tablet.identity.id, "créée une seule fois") }

        let first = try seal(.text("bonjour"), phone, .bundle("  \(tablet.bundle)\n", name: " Ada "))
        XCTAssertEqual(first.contact.name, "Ada")
        XCTAssertEqual(first.contact.fingerprint, tablet.identity.fingerprint)
        XCTAssertTrue(first.isUnverified)
        XCTAssertFalse(first.isBundleOld)
        XCTAssertNil(first.file)
        // Le même paquet, recollé : le même contact, sans changer son nom.
        let second = try seal(.text("encore"), phone, .bundle(tablet.bundle, name: "Autre"))
        XCTAssertEqual(second.contact.id, first.contact.id)
        XCTAssertEqual(second.contact.name, "Ada")
        try phone.keeper.use(.none) {
            try $0.verifyContact(id: first.contact.id, comparedFingerprint: tablet.identity.fingerprint)
        }
        let third = try seal(.text("toujours"), phone, .contact(first.contact.id), delivery: .conversation)
        XCTAssertFalse(third.isUnverified)

        let tokens = [first, second, third].map(\.token).joined(separator: "\n")
        try tablet.keeper.use(.entries) { session in
            let reception = try session.openMessages(tokens)
            let texts = try reception.kept.map { try session.note($0) }
            XCTAssertEqual(texts, ["bonjour", "encore", "toujours"])
            XCTAssertTrue(reception.refused.isEmpty && reception.loose.isEmpty)
        }
    }

    func testSealWithoutNameOrForMyself() throws {
        let phone = try peer(), other = try peer()
        let sealed = try seal(.text("x"), phone, .bundle(other.bundle, name: " "))
        XCTAssertTrue(sealed.contact.name.hasPrefix("Contact "))
        let mine = try seal(.text("à moi"), phone, .bundle(phone.bundle, name: ""))
        XCTAssertEqual(mine.contact.name, "Moi")
        XCTAssertFalse(mine.isUnverified)
        try phone.keeper.use(.entries) { session in
            let id = try XCTUnwrap(session.openMessages(mine.token).kept.first)
            let origin = try XCTUnwrap(session.item(id: id).origin)
            XCTAssertEqual(try session.sender(of: origin), .myself)
        }
        XCTAssertThrowsError(try seal(.text("x"), phone, .bundle("pas un paquet", name: "")))
    }

    // MARK: Recevoir

    /// Un message ne s'ouvre qu'une fois : coffre fermé juste après, son contenu est toujours là.
    func testAnOpenedMessageSurvivesTheLock() throws {
        let phone = try peer(), tablet = try peer()
        let sealed = try seal(.text("ouvre-toi"), phone, .bundle(tablet.bundle, name: "Ada"))
        let id = try tablet.keeper.use(.entries) { try XCTUnwrap($0.openMessages("Tenez : \(sealed.token)").kept.first) }
        tablet.keeper.close()

        let keeper = tablet.device.launch()
        try keeper.open(.unlock, with: .none)
        try keeper.use(.entries) { session in
            XCTAssertEqual(try session.inbox().map(\.id), [id])
            XCTAssertEqual(try session.titles(), [], "hors des entrées en usage tant qu'il n'est pas rangé")
            // Le cœur, lui, ne le rouvrirait pas.
            let again = try session.openMessages(sealed.token)
            XCTAssertTrue(again.kept.isEmpty)
            XCTAssertEqual(again.refused.count, 1)
            XCTAssertThrowsError(try session.openMessages("rien ici"))

            // La fiche ne montre pas le champ de KeyForge.
            XCTAssertFalse(try session.item(id: id).displayFields().contains { $0.label == Inbox.label })
            try session.keep(id, title: " Wi-Fi ", vault: session.firstVault(), asPassword: true)
            XCTAssertTrue(try session.inbox().isEmpty)
            XCTAssertEqual(try session.titles(), ["Wi-Fi"])
            XCTAssertEqual(try session.password(id), "ouvre-toi")
            let item = try session.item(id: id)
            XCTAssertNil(item.origin)
            XCTAssertTrue(item.fields.isEmpty && item.folder.isEmpty && !item.archived)
        }
    }

    /// Un inconnu envoie un identifiant pour une banque : le remplissage automatique ne le propose pas
    /// avant qu'on l'ait rangé.
    func testAReceivedEntryStaysOutOfAutofill() throws {
        let phone = try peer(), tablet = try peer()
        let item = try phone.keeper.add("Banque", password: "piège", site: "banque.fr")
        let sealed = try seal(.item(item), phone, .bundle(tablet.bundle, name: "Ada"))
        try tablet.keeper.use(.entries) { session in
            let id = try XCTUnwrap(session.openMessages(sealed.token).kept.first)
            XCTAssertFalse(try session.autofillIdentities().contains { $0.item == id })
            let received = try session.item(id: id)
            XCTAssertEqual(received.title, "Banque")
            XCTAssertEqual(try session.sender(of: XCTUnwrap(received.origin)), .unknown)
            try session.keep(id, title: "", vault: session.firstVault())
            XCTAssertEqual(try session.titles(), ["Banque"])
            XCTAssertTrue(try session.autofillIdentities().contains { $0.item == id })
        }
    }

    /// L'expéditeur ne peut ni se faire passer pour un autre, ni faire refuser son entrée.
    func testASenderCannotForgeItsOrigin() throws {
        let phone = try peer(), tablet = try peer()
        let forged = InboxOrigin(receivedAt: Date(), sender: tablet.identity.fingerprint, isMine: true)
        func send(_ change: (inout Item) -> Void) throws -> String {
            let id = try phone.keeper.use(.entries) { session in
                var item = newItem(vault: try session.firstVault(), title: "Piège", payload: .login(Login(password: "x")))
                item.setOrigin(forged)
                change(&item)
                _ = try session.saveItem(item: item)
                return item.id
            }
            return try seal(.item(id), phone, .bundle(tablet.bundle, name: "Ada")).token
        }
        let plain = try send { _ in }
        // Plein : le champ de KeyForge n'y tient plus, l'entrée est gardée telle quelle, sans origine.
        let full = try send { item in
            for index in 1..<256 { item.fields.append(CustomField(label: "Champ \(index)", value: "x")) }
        }
        let fuller = try send { item in
            item.setOrigin(nil)
            for index in 0..<256 { item.fields.append(CustomField(label: "Champ \(index)", value: "x")) }
        }
        try tablet.keeper.use(.entries) { session in
            for token in [plain, full] {
                let id = try XCTUnwrap(session.openMessages(token).kept.first)
                XCTAssertEqual(try session.item(id: id).origin?.isMine, false)
            }
            let reception = try session.openMessages(fuller)
            XCTAssertTrue(reception.loose.isEmpty)
            let item = try session.item(id: XCTUnwrap(reception.kept.first))
            XCTAssertNil(item.origin)
            XCTAssertEqual(item.fields.count, 256)
            XCTAssertTrue(item.archived)
            XCTAssertEqual(try session.inbox().count, 3)
        }
    }

    /// Un code que KeyForge ne sait pas lire ne suffit pas à cacher l'expéditeur.
    func testAnUnreadableCodeKeepsItsSender() throws {
        let phone = try peer(), tablet = try peer()
        let id = try phone.keeper.use(.entries) { session in
            let shared = SharedItem(
                title: "Banque", payload: .login(Login(password: "x", otp: "pas un code")), notes: "", fields: []
            )
            return try session.acceptItem(item: shared, vault: session.firstVault())
        }
        let sealed = try seal(.item(id), phone, .bundle(tablet.bundle, name: "Ada"))
        try tablet.keeper.use(.entries) { session in
            let reception = try session.openMessages(sealed.token)
            let item = try session.item(id: XCTUnwrap(reception.kept.first))
            XCTAssertEqual(try session.sender(of: XCTUnwrap(item.origin)), .unknown)
            XCTAssertTrue(item.archived)
            XCTAssertEqual(item.otpText, "pas un code")
        }
    }

    /// Rangé, un message quitte la réserve du cœur ; l'app tuée avant de le ranger, il s'y retrouve, une
    /// seule fois.
    func testAnInterruptedReceptionResumes() throws {
        let phone = try peer(), tablet = try peer()
        let first = try seal(.text("un"), phone, .bundle(tablet.bundle, name: "Ada"))
        let second = try seal(.text("deux"), phone, .bundle(tablet.bundle, name: "Ada"))
        try tablet.keeper.use(.entries) { session in
            _ = try session.openMessages(first.token)
            XCTAssertTrue(try session.waitingMessages().isEmpty)
            // Tuée juste après l'ouverture.
            _ = try session.receive(text: second.token)
            XCTAssertEqual(try session.waitingMessages().count, 1)
        }
        tablet.keeper.close()
        let keeper = tablet.device.launch()
        try keeper.open(.unlock, with: .none)
        try keeper.use(.entries) { session in
            let id = try XCTUnwrap(session.takeWaitingMessages().kept.first)
            XCTAssertEqual(try session.item(id: id).payload, .secureNote(SecureNote(content: "deux")))
            XCTAssertNotNil(try session.item(id: id).origin)
            XCTAssertTrue(try session.waitingMessages().isEmpty)
            XCTAssertEqual(try session.inbox().count, 2)
            XCTAssertEqual(try session.takeWaitingMessages(), Reception())
        }
    }

    func testReceivedFile() throws {
        let phone = try peer(), tablet = try peer()
        let source = try folder().appendingPathComponent("photo.txt")
        try Data("octets".utf8).write(to: source)
        let sealed = try seal(.file(source, mime: "text/plain"), phone, .bundle(tablet.bundle, name: "Ada"))
        let blob = try XCTUnwrap(sealed.file)
        try tablet.keeper.use(.entries) { session in
            let id = try XCTUnwrap(session.openMessages(sealed.token).kept.first)
            let file = try XCTUnwrap(session.item(id: id).origin?.file)
            XCTAssertEqual(file.fileName, "photo.txt")
            XCTAssertEqual(file.blobName, blob.lastPathComponent)
            // Un autre fichier est refusé, et la description reste.
            XCTAssertThrowsError(try session.keepFile(id, blob: source, vault: session.firstVault()))
            XCTAssertEqual(try session.inbox().count, 1)

            let document = try session.keepFile(id, blob: blob, vault: session.firstVault())
            XCTAssertTrue(try session.inbox().isEmpty)
            XCTAssertEqual(try Data(contentsOf: session.exportDocument(id: document)), Data("octets".utf8))
            XCTAssertThrowsError(try session.item(id: id))
        }

        // Un document du coffre part comme un fichier.
        let document = try tablet.keeper.use(.none) { try XCTUnwrap($0.items(query: ItemQuery(filter: ItemFilter(state: .active, kinds: [.document]), sort: .title)).first) }
        let back = try seal(.item(document.id), tablet, .bundle(phone.bundle, name: "Bob"))
        XCTAssertNotNil(back.file)
    }

    /// L'expéditeur inconnu devient un contact : ses messages en attente portent son nom, jusqu'à ce que
    /// son identité change.
    func testTheSenderIsRecognizedOnceAdded() throws {
        let phone = try peer(), tablet = try peer()
        let sealed = try seal(.text("salut"), phone, .bundle(tablet.bundle, name: "Ada"))
        try tablet.keeper.use(.entries) { session in
            let id = try XCTUnwrap(session.openMessages(sealed.token).kept.first)
            func sender() throws -> InboxSender { try session.sender(of: XCTUnwrap(session.item(id: id).origin)) }
            XCTAssertEqual(try sender(), .unknown)

            let bob = try session.addContact(name: "Bob", bundle: phone.bundle)
            XCTAssertEqual(try session.contact(id: bob).exchangeFingerprint, try session.readBundle(text: phone.bundle).exchangeFingerprint)
            XCTAssertEqual(try sender(), .unverified(try session.contact(id: bob)))
            try session.verifyContact(id: bob, comparedFingerprint: phone.identity.fingerprint)
            XCTAssertTrue(try sender().isTrusted)

            // Bob change d'identité : le message, lui, vient toujours de l'ancienne.
            let other = try peer()
            XCTAssertThrowsError(try session.updateContactBundle(id: bob, bundle: other.bundle, change: .refuse)) {
                XCTAssertEqual(($0 as? KeyForgeError)?.code, .fingerprintMismatch)
            }
            XCTAssertTrue(try session.updateContactBundle(id: bob, bundle: other.bundle, change: .accept))
            XCTAssertEqual(try sender(), .unknown)
            // Il y revient : c'est de nouveau lui, à vérifier.
            XCTAssertTrue(try session.updateContactBundle(id: bob, bundle: phone.bundle, change: .accept))
            XCTAssertEqual(try sender(), .unverified(try session.contact(id: bob)))
        }
    }

    /// Renommer une identité ne change ni ses clés, ni son empreinte, ni ce que ses contacts reconnaissent.
    func testRenamingAnIdentity() throws {
        let phone = try peer(), id = phone.identity.id
        try phone.keeper.use(.none) { session in
            try session.renameIdentity(id: id, name: "Téléphone")
            let renamed = try session.identity(id: id)
            XCTAssertEqual(renamed.name, "Téléphone")
            XCTAssertEqual(renamed.fingerprint, phone.identity.fingerprint)
            XCTAssertEqual(try session.readBundle(text: session.identityPublicKey(id: id)).fingerprint, phone.identity.fingerprint)
            XCTAssertThrowsError(try session.renameIdentity(id: id, name: "  "))
        }
    }

    // MARK: Empreintes

    func testFingerprintsSideBySide() {
        let ours = "A1B2-C3D4-0011-FFFF"
        let same = FingerprintComparison(expected: ours, read: " a1b2 c3d4oOil ffff ")
        XCTAssertTrue(same.isSame)
        XCTAssertEqual(same.read, ours)
        let part = FingerprintComparison(expected: ours, read: "A1B2 C3")
        XCTAssertEqual(part.blocks.map(\.verdict), [.same, .missing, .missing, .missing])
        XCTAssertFalse(part.isSame || part.isDifferent)
        let wrong = FingerprintComparison(expected: ours, read: "A1B2-C3D5-0011-FFFF")
        XCTAssertEqual(wrong.blocks.map(\.verdict), [.same, .different, .same, .same])
        XCTAssertTrue(FingerprintComparison(expected: ours, read: ours + "-0").isDifferent)
        XCTAssertFalse(FingerprintComparison(expected: ours, read: "").isDifferent)
        XCTAssertFalse(FingerprintComparison(expected: "", read: "").isSame)
    }

    // MARK: Identités

    func testIdentityGroupsAndSuccessors() throws {
        let phone = try peer()
        try phone.keeper.use(.none) { session in
            let old = try session.createIdentity(name: "Mac d'été / 1", kind: .ssh(.ed25519))
            let other = try session.createIdentity(name: "Serveur", kind: .ssh(.p256))
            let signer = try session.createIdentity(name: "Moi", kind: .signing)
            var all = try session.identities()
            XCTAssertEqual(IdentityGroups(all).current.map(\.type), [.brocolis, .ssh, .signing])
            let mac = try session.identity(id: old)
            XCTAssertEqual(mac.kindLabel, "Clé SSH · Ed25519")
            XCTAssertEqual(mac.privateKeyFileName, "id_mac-d-ete-1")
            XCTAssertEqual(mac.successors(in: all).map(\.id), [other])
            XCTAssertEqual(try session.identity(id: signer).successors(in: all), [])
            XCTAssertFalse(phone.identity.canExportPrivateKey)

            try session.replaceIdentity(id: old, successor: other)
            try session.revokeIdentity(id: signer, reason: "perdue")
            all = try session.identities()
            XCTAssertEqual(IdentityGroups(all).current.map(\.type), [.brocolis, .ssh])
            XCTAssertEqual(IdentityGroups(all).former.count, 2)
            guard case .replaced(_, by: other) = try session.identity(id: old).state() else { return XCTFail("remplacée") }
            guard case .revoked(_, reason: "perdue") = try session.identity(id: signer).state() else { return XCTFail("révoquée") }
            XCTAssertFalse(try session.identity(id: signer).canRenew)
        }
    }

    func testAnExpiredIdentityIsNotInService() {
        let now = Date()
        let identity = IdentitySummary(
            id: UUID(), name: "", identityType: .certificate, algorithm: .x509, fingerprint: "", createdAt: now,
            expiresAt: now, status: .active, hasPrivateKey: false
        )
        XCTAssertEqual(identity.state(at: now), .expired(now))
        XCTAssertEqual(identity.state(at: now.addingTimeInterval(-1)), .inService)
        XCTAssertFalse(identity.canRenew || identity.canExportPrivateKey)
        XCTAssertEqual(identity.privateKeyFileName, "cle.key.pem")
        XCTAssertEqual(NewIdentityKind.all.count, SshAlgorithm.allCases.count + 2)
    }
}

private extension KeyForgeSession {
    func note(_ id: UUID) throws -> SecretString? {
        guard case .secureNote(let note) = try item(id: id).payload else { return nil }
        return note.content
    }
}
