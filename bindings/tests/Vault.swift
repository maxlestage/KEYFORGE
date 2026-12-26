import Foundation

@Sendable func vaultLifecycle(_ workspace: Workspace) throws {
    let folder = workspace.file("coffre"), keys = generateSessionKeys()
    let session = try KeyForgeSession.create(directory: folder, keys: keys)
    let id = try session.add("Banque Élégante 🥦", Login(username: "ada", password: "hunter2", urls: ["https://banque.fr"]))
    try equal(try session.integrity().missingFiles, [])

    let generation = try some(try session.lock())
    try fails(.locked) { try session.items(query: ItemQuery(filter: ItemFilter(state: .all), sort: .title)) }
    try fails(.locked) { try session.generation() }
    try check(try session.lock() == nil, "verrouiller deux fois")

    let reopened = try KeyForgeSession.open(directory: folder, keys: keys, expectedGeneration: generation)
    let summary = try some(try reopened.active().first)
    try equal(summary.id, id)
    try equal(summary.title, "Banque Élégante 🥦")
    try equal(summary.site, "banque.fr")
    try equal(try reopened.login(id).password, "hunter2")

    // Renouveler les clés : les neuves ouvrent, les anciennes non.
    let new = generateSessionKeys()
    try reopened.rotateKeys(keys: new)
    try reopened.rotateDataKeys()
    _ = try reopened.lock()
    try fails(.wrongKey) { try KeyForgeSession.open(directory: folder, keys: keys, expectedGeneration: nil) }
    let last = try KeyForgeSession.open(directory: folder, keys: new, expectedGeneration: generation)
    try equal(try last.login(id).password, "hunter2")
    // Lâcher la session la ferme aussi : la base se rouvre.
}

extension KeyForgeSession {
    func integrity() throws -> IntegrityReport { try verify() }
}

@Sendable func typedErrors(_ workspace: Workspace) throws {
    let folder = workspace.file("coffre"), keys = generateSessionKeys()
    try fails(.missing) { try KeyForgeSession.open(directory: folder, keys: keys, expectedGeneration: nil) }
    let session = try KeyForgeSession.create(directory: folder, keys: keys)
    try fails(.alreadyOpen) { try KeyForgeSession.open(directory: folder, keys: keys, expectedGeneration: nil) }
    try fails(.notFound) { try session.item(id: UUID()) }
    let nameless = newItem(vault: try session.home(), title: "  ", payload: .login(Login()))
    try fails(.invalid) { try session.saveItem(item: nameless) }
    try fails(.refused) { try session.deleteVault(id: try session.home()) }

    // Une base plus ancienne que la dernière connue se voit, et ne s'accepte que sur demande.
    let generation = try some(try session.lock())
    try fails(.rollback) {
        try KeyForgeSession.open(directory: folder, keys: keys, expectedGeneration: generation + 10)
    }
    let older = try KeyForgeSession.openAcceptingOlder(
        directory: folder, keys: keys, expectedGeneration: generation + 10)
    try check(try older.generation() > generation + 10)
    _ = try older.lock()

    try fails(.wrongKey) {
        try KeyForgeSession.open(directory: folder, keys: generateSessionKeys(), expectedGeneration: nil)
    }
    try fails(.alreadyExists) { try KeyForgeSession.create(directory: folder, keys: keys) }
    var short = keys
    short.vault = SecretBytes(Data([1, 2, 3]))
    try fails(.invalid) { try KeyForgeSession.open(directory: folder, keys: short, expectedGeneration: nil) }

    // Une base altérée est refusée, jamais effacée.
    let base = folder.appendingPathComponent("keyforge.redb")
    var bytes = try Data(contentsOf: base)
    for index in stride(from: 4096, to: bytes.count, by: 512) { bytes[index] ^= 0xff }
    try bytes.write(to: base)
    do {
        _ = try KeyForgeSession.open(directory: folder, keys: keys, expectedGeneration: nil)
        throw CheckFailed(message: "base altérée ouverte")
    } catch let error as KeyForgeError {
        try check([.corrupted, .wrongKey].contains(error.code), "\(error.code)")
    }
    try equal(try Data(contentsOf: base).count, bytes.count)
}

@Sendable func everyPayload(_ workspace: Workspace) throws {
    let session = try workspace.session()
    let vault = try session.home()
    let day = Date(timeIntervalSince1970: 1_800_000_000.123)
    let identity = try session.createIdentity(name: "Mac", kind: .ssh(.ed25519))
    let payloads: [Payload] = [
        .login(Login(username: "ada", password: "x", urls: ["a.fr", "b.fr"])),
        .secureNote(SecureNote(content: "ligne 1\nligne 2 é 🥦")),
        .apiSecret(ApiSecret(name: "CLE", value: "v", service: "Stripe", environment: "test", rotateEveryDays: 90)),
        .sshKey(SshKey(algorithm: "ssh-ed25519", publicKey: "ssh-ed25519 AAAA", privateKey: "pem")),
        .certificate(Certificate(pem: "PEM", subject: "CN=a", notAfter: day)),
        .otp(Otp(uri: "otpauth://totp/a:b?secret=JBSWY3DPEHPK3PXP&issuer=a")),
        .recovery(RecoveryCodes(service: "GitHub", codes: [RecoveryCode(code: "a1"), RecoveryCode(code: "b2")])),
        .identity(IdentityRef(identity: identity)),
        .payment(Payment(holder: "Ada", number: "4242424242424242", expiryMonth: 12, expiryYear: 2030, pin: "1234")),
        .passkey(Passkey(
            relyingParty: "a.fr", username: "ada", userHandle: SecretBytes(Data([1, 2])),
            credentialId: Data([3, 4]), privateKey: SecretBytes(Data(repeating: 7, count: 32)))),
    ]
    for payload in payloads {
        var item = newItem(vault: vault, title: "Entrée", payload: payload)
        item.notes = "note"
        item.tags = ["travail"]
        item.folder = "A/B"
        item.fields = [CustomField(label: "PIN", value: "0000"), CustomField(label: "nom", value: "x", hidden: false)]
        item.favorite = true
        item.expiresAt = day
        try equal(try session.saveItem(item: item), .created)
        let saved = try session.item(id: item.id)
        if case .apiSecret(let secret) = saved.payload {
            try equal(secret.value, "v")
            try equal(secret.rotateEveryDays, 90)
        } else if case .login = payload {
            // La date du mot de passe est tenue par le cœur.
        } else if case .otp(let otp) = saved.payload {
            try check(otp.uri.value.hasPrefix("otpauth://totp/"))
        } else {
            try equal(saved.payload, payload)
        }
        try equal(saved.notes, "note")
        try equal(saved.fields, item.fields)
        try equal(saved.expiresAt, day)
        try equal(saved.folder, "A/B")
        try equal(try session.saveItem(item: saved), .unchanged)
    }
    try equal(try session.active().count, payloads.count)
    let logins = ItemFilter(state: .active, kinds: [.login, .payment], favorites: true)
    try equal(try session.items(query: ItemQuery(filter: logins, sort: .created)).count, 2)
}

/// `newItem` ne fait que traverser le pont dans les deux sens : ce qui en revient est ce qui y est
/// entré, sans que le cœur n'ait rien rangé ni complété.
@Sendable func everyField(_ workspace: Workspace) throws {
    let day = Date(timeIntervalSince1970: 1_800_000_000.123), other = day.addingTimeInterval(1)
    let odd = "l'œuf\u{0}\r\n\t« 🥦👩‍👩‍👧 » e\u{301} é \u{202E}", long = String(repeating: "é🥦", count: 50_000)
    let bytes = Data((0...255).map { UInt8($0) })
    let payloads: [ItemKind: Payload] = [
        .login: .login(Login(
            username: odd, password: SecretString(long), urls: ["", odd], otp: "code", passwordChangedAt: day)),
        .secureNote: .secureNote(SecureNote(content: SecretString(odd))),
        .apiSecret: .apiSecret(ApiSecret(
            name: "n", value: "v", service: "s", project: UUID(), environment: "e", rotatedAt: day,
            rotateEveryDays: .max)),
        .sshKey: .sshKey(SshKey(
            algorithm: "a", publicKey: "publique", privateKey: "privée", passphrase: "phrase", fingerprint: "f")),
        .certificate: .certificate(Certificate(
            pem: "p", privateKey: "k", subject: "s", issuer: "i", fingerprint: "f", notBefore: day, notAfter: other)),
        .otp: .otp(Otp(uri: SecretString(odd))),
        .recovery: .recovery(RecoveryCodes(
            service: "s", codes: [RecoveryCode(code: "un", usedAt: day), RecoveryCode(code: "deux")])),
        .identity: .identity(IdentityRef(identity: UUID())),
        .document: .document(Document(file: UUID(), fileName: "f", mime: "m", size: .max)),
        .payment: .payment(Payment(
            holder: "h", number: "n", expiryMonth: .max, expiryYear: .max, securityCode: "s", pin: "p")),
        .passkey: .passkey(Passkey(
            relyingParty: "r", username: "u", userHandle: SecretBytes(bytes), credentialId: Data(),
            privateKey: SecretBytes(Data(bytes.reversed())))),
    ]
    try equal(Set(payloads.keys), Set(ItemKind.allCases))
    let vault = UUID()
    for (kind, payload) in payloads {
        let item = newItem(vault: vault, title: odd, payload: payload)
        try check(item.payload == payload, "\(kind)")
        try check(item.vault == vault && item.title.utf8.elementsEqual(odd.utf8), "\(kind)")
    }
    // Les mêmes caractères écrits autrement sont un autre mot de passe.
    try check(SecretString("\u{E9}") != SecretString("e\u{301}"), "é composé et décomposé")
    try equal(Set<SecretString>(["\u{E9}", "e\u{301}", "\u{E9}"]).count, 2)
}

/// L'éditeur n'a que ce que l'utilisateur colle : le cœur en lit le reste.
@Sendable func pastedKeys(_ workspace: Workspace) throws {
    let session = try workspace.session()
    let identity = try session.createIdentity(name: "Mac", kind: .ssh(.p256))
    let pem = try session.exportIdentityPrivateKey(id: identity, passphrase: "une phrase")
    try fails(.wrongPassphrase) { try readSshKey(privateKey: pem, passphrase: "fausse") }
    let key = try readSshKey(privateKey: pem, passphrase: "une phrase")
    try equal(key.fingerprint, try session.identity(id: identity).fingerprint)
    try check(try session.identityPublicKey(id: identity).hasPrefix(key.publicKey))
    try check(key.privateKey == pem && key.algorithm == "ecdsa-sha2-nistp256")

    // Un certificat P-256 d'essai, de crates/keyforge-identity/tests/fixtures.
    let folder = URL(fileURLWithPath: CommandLine.arguments[2])
    let data = try Data(contentsOf: folder.appendingPathComponent("p256.pem"))
    let privateKey = SecretString(try String(contentsOf: folder.appendingPathComponent("p256.key"), encoding: .utf8))
    let certificate = try readCertificate(certificate: data, privateKey: privateKey)
    try check(!certificate.subject.isEmpty && certificate.fingerprint.count == 64)
    let item = newItem(vault: try session.home(), title: "Site", payload: .certificate(certificate))
    try equal(try session.saveItem(item: item), .created)
    try equal(try session.itemSummary(id: item.id).expiresAt, try some(certificate.notAfter))
    try fails(.damaged) { try readCertificate(certificate: Data("rien".utf8), privateKey: nil) }
}

@Sendable func itemActions(_ workspace: Workspace) throws {
    let session = try workspace.session()
    let id = try session.add("Épicerie", Login(username: "ada", password: "un"))
    let other = try session.add("Banque", Login(username: "bob", password: "deux"))

    var item = try session.item(id: id)
    guard case .login(var login) = item.payload else { throw CheckFailed(message: "type") }
    login.password = "nouveau"
    item.payload = .login(login)
    try equal(try session.saveItem(item: item), .updated)
    let versions = try session.revisions(id: id)
    try equal(versions.count, 1)
    try check(versions[0].secretReplaced)
    guard case .login(let old) = try session.revision(id: versions[0].id).payload else {
        throw CheckFailed(message: "type")
    }
    try equal(old.password, "un")
    try equal(try session.restoreRevision(id: versions[0].id), .updated)
    try equal(try session.login(id).password, "un")

    // Plusieurs d'un coup : toutes, ou aucune.
    let home = try session.home()
    let batch = ["A", "B"].map { newItem(vault: home, title: $0, payload: .login(Login(password: "x"))) }
    try equal(try session.saveItems(items: batch), [.created, .created])
    let nameless = newItem(vault: home, title: " ", payload: .login(Login()))
    let other2 = newItem(vault: home, title: "C", payload: .login(Login()))
    try fails(.invalid) { try session.saveItems(items: [other2, nameless]) }
    try fails(.notFound) { try session.item(id: other2.id) }
    _ = try session.trash(ids: batch.map(\.id))
    _ = try session.purge(ids: batch.map(\.id))

    // Casse et accents indifférents ; les secrets ne se cherchent pas.
    try equal(try session.active("EPICERIE").map(\.id), [id])
    try equal(try session.active("deux").count, 0)

    try equal(try session.addTag(ids: [id, other], tag: "Maison"), 2)
    try equal(try session.tags(filter: ItemFilter(state: .active)), ["Maison"])
    // Dossiers et étiquettes d'un coup, sous-dossiers compris.
    _ = try session.setFolder(ids: [id], folder: "Travail/Clients")
    _ = try session.setFolder(ids: [other], folder: "Travail")
    try equal(try session.renameFolder(folder: "travail", newName: "Bureau"), 2)
    try equal(try session.folderSummaries(), [
        LabelSummary(name: "Bureau", active: 2, archived: 0, trashed: 0),
        LabelSummary(name: "Bureau/Clients", active: 1, archived: 0, trashed: 0),
    ])
    try equal(try session.deleteFolder(folder: "Bureau"), 2)
    try equal(try session.itemSummary(id: id).folder, "Clients")
    try fails(.invalid) { try session.renameFolder(folder: "", newName: "Bureau") }
    try equal(try session.renameTag(tag: "maison", newName: "Foyer"), 2)
    try equal(try session.tagSummaries(), [LabelSummary(name: "Foyer", active: 2, archived: 0, trashed: 0)])
    try fails(.invalid) { try session.renameTag(tag: "Foyer", newName: " ") }
    try equal(try session.deleteTag(tag: "foyer"), 2)
    try equal(try session.tagSummaries(), [])
    try equal(try session.setFavorite(ids: [id], favorite: true), 1)
    let work = try session.createVault(details: VaultDetails(name: "Travail", icon: "briefcase"))
    try equal(try session.moveItems(ids: [other], vault: work), 1)
    try equal(try session.vaults().map(\.active), [1, 1])
    // Un lot est entier ou nul.
    try fails(.notFound) { try session.trash(ids: [id, UUID()]) }
    try equal(try session.trash(ids: [id]), 1)
    try check(try some(try session.itemSummary(id: id).trashedAt).timeIntervalSinceNow > -60)
    try equal(try session.restore(ids: [id]), 1)
    try equal(try session.trash(ids: [id, other]), 2)
    try equal(try session.emptyTrash(vault: nil), 2)
    try equal(try session.deleteVault(id: work), 0)
}

@Sendable func boundaryTypes(_ workspace: Workspace) throws {
    // Un secret imprimé, interpolé ou inspecté ne se montre pas.
    let login = Login(username: "ada", password: "hunter2", otp: "JBSWY3DPEHPK3PXP")
    let item = newItem(vault: UUID(), title: "t", payload: .login(login))
    var dumped = ""
    dump(item, to: &dumped)
    for text in ["\(item)", String(reflecting: item), dumped, "\(generateSessionKeys())"] {
        try check(!text.contains("hunter2") && !text.contains("JBSWY3") && !text.contains("32 bytes"), text)
    }

    // Les dates gardent la milliseconde, et une date absurde n'arrête pas l'app.
    let policy = privacyLevels()[0].policy
    let copied = Date(timeIntervalSince1970: 1_798_761_600.987)
    let expiry = clipboardExpiry(policy: policy, copiedAt: copied)
    try equal((expiry.timeIntervalSince(copied) * 1000).rounded(), Double(policy.clipboardClear) * 1000)
    for date in [Date.distantPast, .distantFuture, Date(timeIntervalSince1970: .infinity), Date(timeIntervalSince1970: .nan)] {
        _ = mustClearClipboard(policy: policy, copiedAt: date)
    }

    // Un nombre négatif ne déborde pas, et un chemin garde ses accents et ses espaces.
    let session = try workspace.session("Coffre d'été ñ")
    let codes = newItem(
        vault: try session.home(), title: "Codes",
        payload: .recovery(RecoveryCodes(codes: [RecoveryCode(code: "a1b2")])))
    _ = try session.saveItem(item: codes)
    try equal(try session.useRecoveryCode(id: codes.id, index: -5), "a1b2")
    let file = try workspace.write("Relevé n°1 #50%.txt", "contenu")
    let document = try session.addDocument(
        file: file, document: NewDocument(vault: try session.home(), mime: "text/plain"))
    let copy = try session.exportDocument(id: document)
    try equal(copy.lastPathComponent, "Relevé n°1 #50%.txt")
    try equal(try String(contentsOf: copy, encoding: .utf8), "contenu")
}

@Sendable func concurrency(_ workspace: Workspace) async throws {
    let session = try workspace.session()
    let vault = try session.home()
    let ids = try await withThrowingTaskGroup(of: UUID.self) { group in
        for rank in 0..<32 {
            group.addTask {
                let item = newItem(vault: vault, title: "Entrée \(rank)", payload: .login(Login(password: "x")))
                _ = try session.saveItem(item: item)
                _ = try session.active("\(rank)")
                return item.id
            }
        }
        return try await group.reduce(into: Set<UUID>()) { $0.insert($1) }
    }
    try equal(ids.count, 32)
    try equal(Set(try session.active().map(\.id)), ids)

    // Verrouiller pendant que d'autres tâches travaillent : elles finissent, ou apprennent que c'est
    // verrouillé. Rien d'autre.
    let outcomes = try await withThrowingTaskGroup(of: Bool.self) { group in
        for rank in 0..<24 {
            group.addTask {
                do {
                    if rank == 12 { return try session.lock() != nil }
                    _ = try session.setFavorite(ids: Array(ids), favorite: rank.isMultiple(of: 2))
                    return true
                } catch let error as KeyForgeError where error.code == .locked {
                    return false
                }
            }
        }
        return try await group.reduce(into: [Bool]()) { $0.append($1) }
    }
    try equal(outcomes.count, 24)
    try fails(.locked) { try session.vaults() }
}
