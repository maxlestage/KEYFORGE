import Foundation

@Sendable func validationCodes(_ workspace: Workspace) throws {
    // Le secret du RFC 6238, dont les codes sont publics.
    let uri = SecretString("otpauth://totp/Exemple:ada?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Exemple&digits=8")
    let details = try readOtp(text: uri)
    try equal(details.issuer, "Exemple")
    try equal(details.account, "ada")
    try equal(details.digits, 8)
    try equal(details.period, 30)
    try equal(groupedCode(code: "123456").value.filter(\.isNumber), "123456")
    try fails(.invalid) { try readOtp(text: "pas un code !") }

    // Une clé nue, et ses paramètres donnés à côté par le site.
    let key: SecretString = "gezd gnbv gy3t qojq gezd gnbv gy3t qojq"
    let link = try otpLink(
        secret: key, algorithm: .sha256, kind: .totp(period: 60), digits: 8, issuer: "Banque", account: "ada")
    let typed = try readOtp(text: link)
    try equal(typed.uri, link)
    try check(typed.algorithm == "SHA256" && typed.digits == 8 && typed.period == 60)
    try check(typed.issuer == "Banque" && typed.account == "ada")
    let counting = try otpLink(secret: key, algorithm: .sha1, kind: .hotp(counter: 7))
    try check(try readOtp(text: counting).period == nil && readOtp(text: counting).digits == 6)
    try check(counting.value.contains("counter=7"))
    try fails(.invalid) { try otpLink(secret: link, algorithm: .sha1, kind: .totp(period: 30)) }
    try fails(.invalid) { try otpLink(secret: key, algorithm: .sha1, kind: .totp(period: 301)) }
    try fails(.invalid) { try otpLink(secret: key, algorithm: .sha1, kind: .totp(period: 30), digits: 9) }

    let session = try workspace.session()
    let id = try session.add("Exemple", Login(username: "ada", password: "x", otp: uri))
    guard case .timed(let code, let remaining, let period) = try session.code(id: id) else {
        throw CheckFailed(message: "un code à l'heure")
    }
    try equal(code.value.count, 8)
    try check((1...30).contains(remaining) && period == 30)
    if case .timed(let same, _, _) = try otpCode(text: uri) {
        // Une période a pu passer entre les deux.
        try check(same == code || remaining <= 2)
    }
    try check(try some(try session.active().first).hasOtp)

    // Le compteur du RFC 4226 : chaque code ne sort qu'une fois.
    let counter = newItem(
        vault: try session.home(), title: "Compteur",
        payload: .otp(Otp(uri: "otpauth://hotp/a?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0")))
    _ = try session.saveItem(item: counter)
    try equal(try session.code(id: counter.id), .onDemand)
    try equal(try session.nextCode(id: counter.id), "755224")
    try equal(try session.nextCode(id: counter.id), "287082")

    let codes = try readRecoveryCodes(text: "- a1b2c3\n- d4e5f6\n\n")
    let backup = newItem(vault: try session.home(), title: "Secours", payload: .recovery(RecoveryCodes(codes: codes)))
    _ = try session.saveItem(item: backup)
    try equal(try session.useRecoveryCode(id: backup.id, index: nil), "a1b2c3")
    try equal(try session.useRecoveryCode(id: backup.id, index: 1), "d4e5f6")
    try fails(.notUsable) { try session.useRecoveryCode(id: backup.id, index: nil) }
    // Coché par erreur : il resservira, sans version de plus dans l'historique.
    try session.releaseRecoveryCode(id: backup.id, index: 1)
    try equal(try session.revisions(id: backup.id).count, 0)
    try equal(try session.useRecoveryCode(id: backup.id, index: nil), "d4e5f6")
    try fails(.notFound) { try session.releaseRecoveryCode(id: backup.id, index: 9) }
}

@Sendable func generator(_ workspace: Workspace) throws {
    let modes = secretModes()
    try equal(modes.count, SecretMode.allCases.count)
    for mode in modes {
        let secret = try forgeSecret(recipe: mode.recipe)
        try equal(secret.mode, mode.mode)
        try check(!secret.value.isEmpty && !secret.strength.crackTime.isEmpty, mode.title)
        try check(try forgeSecret(recipe: mode.recipe).value != secret.value, mode.title)
    }
    for profile in secretProfiles() {
        try check(try forgeSecret(recipe: profile.recipe).strength.bits > 0, profile.title)
    }
    let limits = generatorLimits()
    let long = try forgeSecret(recipe: .password(PasswordRecipe(length: 5000, symbols: false)))
    try equal(long.value.value.count, Int(limits.passwordLength.max))
    try check(long.value.value.allSatisfy { $0.isLetter || $0.isNumber })
    let phrase = try forgeSecret(recipe: .passphrase(PassphraseRecipe(separator: .dot, wordCount: 6)))
    try equal(phrase.value.value.split(separator: ".").count, 6)
    try equal(passphraseWords().count, 1024)
    try fails(.invalid) { try forgeSecret(recipe: .template(TemplateRecipe(pattern: "abc"))) }
    let uuids = try forgeSecret(recipe: .uuid(UuidRecipe(version: .v7, count: 900, uppercase: true, hyphens: false)))
    let lines = uuids.value.value.split(separator: "\n")
    try equal(lines.count, Int(limits.uuidCount.max))
    try check(lines.allSatisfy { $0.count == 32 && $0.allSatisfy { "0123456789ABCDEF".contains($0) } })

    let weak = try reviewPassword(password: "azerty")
    try check(weak.strength.level == .veryWeak && !weak.suggestions.isEmpty)
    try check(weak.rules.contains { !$0.passed })
    let strong = try reviewPassword(password: long.value)
    try check(strong.strength.level == .excellent && strong.strength.gauge <= 1)
    // Ce qu'un clavier peut donner de pire.
    for text in ["", "👩‍👩‍👧", "e\u{301}e\u{301}", String(repeating: "é🥦", count: 5000)] {
        _ = try reviewPassword(password: SecretString(text))
    }
}

/// Les conversions du trousseau : ce que l'app range et que l'extension relit.
@Sendable func autofill(_ workspace: Workspace) throws {
    let folder = workspace.file("coffre"), keys = generateSessionKeys()
    let session = try KeyForgeSession.create(directory: folder, keys: keys)
    let id = try session.add(
        "Banque", Login(username: "ada", password: "ancien", urls: ["https://banque.fr/connexion"]))
    let services = ["banque.fr"], here = AutofillDestination.services(services)
    try check(try session.autofillIdentities().contains { $0.item == id && $0.service == "banque.fr" && $0.kind == .password })

    // L'extension : l'instantané et sa clé, jamais la base.
    let reader = try AutofillReader.open(key: keys.autofill, snapshot: try session.autofillSnapshot(), deposits: [])
    let list = try reader.list(wanted: .password, services: services)
    try equal(list.suggested.map(\.id), [id])
    try equal(try reader.credential(id: id, destination: here).password, "ancien")
    try fails(.refused) { try reader.credential(id: id, destination: .services(["pirate.fr"])) }
    try fails(.wrongKey) {
        try AutofillReader.open(key: keys.vault, snapshot: try session.autofillSnapshot(), deposits: [])
    }

    // Elle enregistre un nouveau mot de passe, puis une passkey : deux dépôts.
    let request = SaveRequest(service: "banque.fr", username: "ada", password: "nouveau")
    guard case .update(let entry) = try reader.savePlan(request: request) else {
        throw CheckFailed(message: "une mise à jour")
    }
    try equal(entry.id, id)
    let saved = try some(try reader.save(request: request))
    try check(try reader.save(request: request) == nil, "déjà enregistré")
    let created = try reader.createPasskey(
        request: PasskeyRequest(relyingParty: "banque.fr", username: "ada", userHandle: Data([9]), algorithms: [-7]),
        flags: PasskeyFlags(userPresent: true, userVerified: true))
    let hash = Data(repeating: 1, count: 32), credential = created.passkey.credentialId
    let flags = PasskeyFlags(userPresent: true, userVerified: true)
    try equal(try reader.passkeys(relyingParty: "banque.fr", allowed: []).map(\.credentialId), [credential])
    let answer = try reader.signIn(
        credentialId: credential, relyingParty: "banque.fr", allowed: [credential], clientDataHash: hash, flags: flags)
    try equal(answer.userHandle, SecretBytes(Data([9])))
    try check(!answer.signature.isEmpty)
    try fails(.invalid) {
        try reader.signIn(
            credentialId: credential, relyingParty: "banque.fr", allowed: [], clientDataHash: Data([1]), flags: flags)
    }

    // L'app verse les dépôts ; les reverser ne change rien ; un dépôt illisible est gardé.
    let damaged = Deposit(id: UUID(), data: Data([1, 2, 3]))
    let ingested = try session.ingest(deposits: [saved, created.deposit, damaged], previousKey: nil)
    try equal(Set(ingested.done), [saved.id, created.deposit.id])
    try equal(ingested.refused, [damaged.id])
    try equal(try session.login(id).password, "nouveau")
    try equal(try session.revisions(id: id).count, 1)
    let generation = try session.generation()
    try equal(try session.ingest(deposits: [saved], previousKey: nil).done, [saved.id])
    try equal(try session.generation(), generation)
    try equal(try session.active().filter { $0.kind == .passkey }.count, 1)

    // Un dépôt scellé par l'ancienne clé, après un renouvellement.
    let next = try some(try reader.save(request: SaveRequest(service: "mail.fr", username: "ada", password: "x")))
    let new = generateSessionKeys()
    try session.rotateKeys(keys: new)
    try equal(try session.ingest(deposits: [next], previousKey: nil).refused, [next.id])
    try equal(try session.ingest(deposits: [next], previousKey: keys.autofill).done, [next.id])
    let fresh = try AutofillReader.open(key: new.autofill, snapshot: try session.autofillSnapshot(), deposits: [next])
    try equal(try fresh.list(wanted: .password, services: ["mail.fr"]).suggested.count, 1)
}

/// L'app réinstallée : le trousseau a gardé l'instantané, sa clé et un dépôt ; le coffre, lui, est neuf.
@Sendable func autofillImport(_ workspace: Workspace) throws {
    let keys = generateSessionKeys()
    let old = try KeyForgeSession.create(directory: workspace.file("ancien"), keys: keys)
    let code = SecretString("otpauth://totp/Exemple:ada?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Exemple")
    let bank = try old.add("Banque", Login(username: "ada", password: "un", urls: ["banque.fr"], otp: code))
    let forum = try old.add("Forum", Login(username: "ada", password: "deux", urls: ["banque.fr"]))
    try equal(try old.setFavorite(ids: [forum], favorite: true), 1)
    let snapshot = try old.autofillSnapshot()

    // Les favorites d'abord, à site égal.
    let reader = try AutofillReader.open(key: keys.autofill, snapshot: snapshot, deposits: [])
    let list = try reader.list(wanted: .password, services: ["banque.fr"])
    try equal(list.suggested.map(\.id), [forum, bank])
    try equal(list.suggested.map(\.favorite), [true, false])
    let created = try reader.createPasskey(
        request: PasskeyRequest(relyingParty: "banque.fr", username: "ada", userHandle: Data([9]), algorithms: [-7]),
        flags: PasskeyFlags(userPresent: true, userVerified: true))

    let new = try workspace.session("neuf"), vault = try new.home()
    try fails(.wrongKey) {
        try new.importAutofill(key: keys.vault, snapshot: snapshot, deposits: [], vault: vault)
    }
    try fails(.wrongKey) {
        try new.importAutofill(key: keys.autofill, snapshot: Data(snapshot.dropLast()), deposits: [], vault: vault)
    }
    try equal(try new.active().count, 0)
    let report = try new.importAutofill(
        key: keys.autofill, snapshot: snapshot, deposits: [created.deposit], vault: vault)
    try equal(Set(report.created), [bank, forum])
    try equal(report.deposits, IngestedDeposits(done: [created.deposit.id], refused: []))
    try check(report.verified && report.refused == 0 && report.conflicts.isEmpty && report.updated.isEmpty)
    try equal(try new.login(bank).password, "un")
    try check(try some(try new.active("Banque").first { $0.kind == .login }).hasOtp)
    try check(try new.itemSummary(id: forum).favorite)
    try equal(try new.active().filter { $0.kind == .passkey }.count, 1)

    // Changée depuis des deux côtés : les deux versions restent. La refaire ne change rien.
    var item = try new.item(id: bank)
    guard case .login(var login) = item.payload else { throw CheckFailed(message: "type") }
    login.password = "trois"
    item.payload = .login(login)
    try equal(try new.saveItem(item: item), .updated)
    let generation = try new.generation()
    let again = try new.importAutofill(
        key: keys.autofill, snapshot: snapshot, deposits: [created.deposit], vault: vault)
    try equal(again.unchanged, 2)
    try check(again.verified)
    try equal(try new.generation(), generation)
    try equal(try new.login(bank).password, "trois")
}

@Sendable func synchronisation(_ workspace: Workspace) throws {
    let left = try workspace.session("iphone"), right = try workspace.session("ipad")
    let key = try some(try proposeSyncKey(keyforge1CloudKey: nil, elements: []))
    var cloud: [String: SyncElement] = [:]
    func sync(_ session: KeyForgeSession) throws -> SyncReport {
        let report = try session.sync(key: key, elements: Array(cloud.values), sources: KeyForge1Sources())
        for element in report.publish { cloud[element.name] = element }
        for name in report.unpublish { cloud[name] = nil }
        return report
    }
    let id = try left.add("Banque", Login(username: "ada", password: "hunter2"))
    try fails(.refused) { try right.checkReadyToRestore(syncKey: key) }
    try check(try sync(left).sent > 0)
    try check(try sync(right).autofill)
    try equal(try right.login(id).password, "hunter2")
    try right.checkReadyToRestore(syncKey: key)
    try check(try right.isSyncing())
    _ = try right.trash(ids: [id])
    _ = try right.purge(ids: [id])
    _ = try sync(right)
    try equal(try sync(left).deleted, 1)
    try equal(try left.active().count, 0)
    // Des éléments sans leur clé : attendre, jamais en ranger une autre.
    try check(try proposeSyncKey(keyforge1CloudKey: nil, elements: Array(cloud.values)) == nil)
    try left.leaveSync()
    try check(try !left.isSyncing())
}
