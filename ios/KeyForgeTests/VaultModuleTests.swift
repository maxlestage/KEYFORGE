import XCTest
@testable import KeyForge

/// Le module Coffre sans ses vues : saisir chaque type, lister, comparer, cocher. Contre le vrai cœur.
final class VaultModuleTests: XCTestCase {
    @MainActor
    private func openStore() async throws -> VaultStore {
        let (store, _) = try FakeDevice(self).store()
        await store.refresh()
        let isOpen = await store.proceed(with: .start)
        XCTAssertTrue(isOpen)
        return store
    }

    private func draft(_ kind: ItemKind, _ title: String = "", _ change: (inout ContentDraft) -> Void = { _ in }) throws -> ItemDraft {
        var draft = try XCTUnwrap(ItemDraft(new: kind))
        draft.title = title
        change(&draft.content)
        return draft
    }

    // MARK: Saisir

    /// Chaque type s'enregistre, se relit, et une saisie sans changement ne touche à rien.
    @MainActor
    func testEveryKindRoundTrip() async throws {
        let store = try await openStore()
        let ssh = try await store.change(.none) { session in
            let id = try session.createIdentity(name: "Mac", kind: .ssh(.ed25519))
            return try session.exportIdentityPrivateKey(id: id, passphrase: "mots de la clé")
        }
        var card = PaymentDraft()
        (card.holder, card.number, card.month, card.year) = (" Ada ", "4242 4242 4242 4242", 3, 2031)
        var api = ApiSecretDraft()
        (api.name, api.value, api.service, api.rotateEveryDays) = ("STRIPE_KEY", "sk_1", "Stripe", 90)
        var codes = RecoveryDraft()
        (codes.service, codes.list) = ("GitHub", "- aaaa\n\nbbbb\naaaa")
        let contents: [ContentDraft] = [
            .login(LoginDraft(username: "ada", password: "p")), .note("le code du garage"), .payment(card), .api(api),
            .ssh(SshKeyDraft(privateKey: ssh, passphrase: "mots de la clé")),
            .certificate(CertificateDraft(pem: Self.certificate, privateKey: Self.certificateKey)),
            .otp(OtpDraft(text: "JBSW Y3DP EHPK 3PXP", account: "ada")), .recovery(codes),
        ]
        XCTAssertEqual(contents.map(\.kind).count, ContentDraft.kinds.count)
        for content in contents {
            var draft = try draft(content.kind, "Entrée") { $0 = content }
            XCTAssertNil(draft.problem(since: nil), "\(content.kind)")
            (draft.tags, draft.typedTag, draft.folder) = (["un"], " deux, ", "A/B")
            draft.expiresAt = Date(timeIntervalSince1970: 1_900_000_000)
            var field = FieldDraft()
            (field.label, field.value, field.isHidden) = ("Agence", "0042", false)
            draft.fields = [field, FieldDraft()]
            let ids = try await store.create(draft)
            let id = try XCTUnwrap(ids.first)
            let item = try await store.item(id)
            XCTAssertEqual(item.payload.kind, content.kind)
            XCTAssertEqual(item.tags, ["un", "deux"])
            XCTAssertEqual(item.folder, "A/B")
            XCTAssertEqual(item.expiresAt, draft.expiresAt)
            XCTAssertEqual(item.fields, [CustomField(label: "Agence", value: "0042", hidden: false)])

            let same = ItemDraft(item)
            var untouched = item
            XCTAssertNil(same.problem(since: same))
            XCTAssertTrue(try same.apply(to: &untouched, since: same))
            XCTAssertEqual(untouched, item, "\(content.kind)")

            // Seul le titre change : le contenu n'est pas relu ni réécrit.
            var renamed = same
            renamed.title = "Autre"
            try await store.update(id, with: renamed, since: same)
            let after = try await store.item(id)
            XCTAssertEqual(after.title, "Autre")
            XCTAssertEqual(after.payload, item.payload)

            switch item.payload {
            case .payment(let card):
                XCTAssertEqual([card.holder, String(card.expiryMonth), String(card.expiryYear)], ["Ada", "3", "2031"])
            case .apiSecret(let secret): XCTAssertEqual(secret.rotateEveryDays, 90)
            case .sshKey(let key):
                XCTAssertEqual(key.algorithm, "ssh-ed25519")
                XCTAssertTrue(key.fingerprint.hasPrefix("SHA256:"))
                XCTAssertEqual(key.privateKey, ssh)
            case .certificate(let certificate):
                XCTAssertTrue(certificate.subject.contains("exemple.fr"))
                XCTAssertNotNil(certificate.notAfter)
            case .otp(let otp):
                let details = try readOtp(text: otp.uri)
                XCTAssertEqual([details.issuer, details.account], ["Entrée", "ada"])
            case .recovery(let codes): XCTAssertEqual(codes.codes.map(\.code), ["aaaa", "bbbb"])
            default: break
            }
        }
    }

    /// Une entrée neuve suit les réglages du générateur, et l'éditeur part des mêmes.
    func testNewLoginFollowsTheGenerator() throws {
        let key = AppSettings.Keys.passwordOptions, before = UserDefaults.standard.data(forKey: key)
        defer { UserDefaults.standard.set(before, forKey: key) }
        let options = PasswordOptions(length: 33, uppercase: false, symbols: false)
        UserDefaults.standard.set(try JSONEncoder().encode(options), forKey: key)
        guard case .login(let login) = try draft(.login).content else { return XCTFail("un identifiant") }
        XCTAssertEqual(login.password.value.count, 33)
        XCTAssertTrue(login.password.value.allSatisfy { $0.isLowercase || $0.isNumber })
        let forge = PasswordForge(login)
        XCTAssertEqual(forge.options, options)
        XCTAssertEqual(forge.summary(of: login.password), "33 caractères, minuscules et chiffres.")
        XCTAssertEqual(PasswordForge(LoginDraft(password: "ancien")).options, options)
    }

    /// Tirer ne perd jamais le mot de passe d'avant, et la note ne parle que de ce qui vient d'être tiré.
    func testForgingKeepsThePrevious() {
        var password: SecretString = "ancien"
        var forge = PasswordForge(LoginDraft(password: password))
        forge.options = PasswordOptions(length: 12)
        XCTAssertNil(forge.summary(of: password))
        XCTAssertFalse(forge.canRestore(over: password))
        forge.draw(replacing: &password)
        forge.options.length = 16
        forge.draw(replacing: &password)
        let drawn = password
        XCTAssertEqual(drawn.value.count, 16)
        XCTAssertEqual(forge.summary(of: password), "16 caractères, majuscules, minuscules, chiffres et symboles.")
        XCTAssertTrue(forge.canRestore(over: password))
        forge.restore(over: &password)
        XCTAssertEqual(password, "ancien")
        XCTAssertNil(forge.summary(of: password))
        // Et l'inverse.
        forge.restore(over: &password)
        XCTAssertEqual(password, drawn)
        // Un mot de passe retouché à la main se retrouve aussi.
        password = "retouché"
        XCTAssertNil(forge.summary(of: password))
        forge.draw(replacing: &password)
        forge.restore(over: &password)
        XCTAssertEqual(password, "retouché")

        // Celui d'une entrée neuve vient d'être forgé : rien à remettre.
        let new = LoginDraft.forged(PasswordOptions(length: 12))
        (password, forge) = (new.password, PasswordForge(new))
        forge.draw(replacing: &password)
        XCTAssertFalse(forge.canRestore(over: password))
    }

    func testPasswordSummary() throws {
        var options = PasswordOptions(uppercase: false, lowercase: false, symbols: false, excludeAmbiguous: true)
        XCTAssertEqual(options.summary(length: 20), "20 caractères, chiffres, sans les caractères ambigus.")
        // Tout coupé, le cœur prend les minuscules : la note le dit.
        (options.digits, options.excludeAmbiguous) = (false, false)
        XCTAssertEqual(options.summary(length: 20), "20 caractères, minuscules, faute d'autre choix.")
        let password = try XCTUnwrap(LoginDraft.newPassword(options))
        XCTAssertTrue(password.value.allSatisfy(\.isLowercase))
    }

    func testWhatIsMissing() throws {
        for kind in ContentDraft.kinds where kind != .login {
            let empty = try draft(kind)
            XCTAssertNotNil(empty.problem(since: nil), "\(kind)")
            XCTAssertNotNil(try draft(kind, "Titre").problem(since: nil), "\(kind)")
        }
        XCTAssertNil(ItemDraft(new: .document))
        XCTAssertNil(ItemDraft(new: .passkey))
        // Le contenu donne son nom à l'entrée.
        let link: SecretString = "otpauth://totp/ACME:john?secret=JBSWY3DPEHPK3PXP&issuer=ACME"
        let code = try draft(.otp) { $0 = .otp(OtpDraft(text: link)) }
        XCTAssertNil(code.problem(since: nil))
        XCTAssertEqual(code.fullTitle, "ACME")
        XCTAssertNotNil(try draft(.otp, "x") { $0 = .otp(OtpDraft(text: "pas un code")) }.problem(since: nil))
        let site = try draft(.login) { content in
            var login = LoginDraft(password: "p")
            login.urls = ["www.banque.fr/compte"]
            content = .login(login)
        }
        XCTAssertNil(site.problem(since: nil))
        XCTAssertEqual(site.fullTitle, "www.banque.fr")
        var unnamed = try draft(.secureNote, "Note") { $0 = .note("x") }
        var field = FieldDraft()
        field.value = "valeur"
        unnamed.fields = [field]
        XCTAssertNotNil(unnamed.problem(since: nil), "un champ rempli a un nom")
    }

    /// Un modèle donne des champs à une note : un seul suffit, et ceux laissés vides ne se rangent pas.
    @MainActor
    func testTemplates() async throws {
        let store = try await openStore()
        for template in ItemTemplate.allCases {
            var draft = ItemDraft(new: template)
            XCTAssertEqual(draft.kind, .secureNote)
            XCTAssertEqual(draft.fullTitle, template.label)
            XCTAssertNotNil(draft.problem(since: nil), "un modèle laissé vide ne se range pas")
            let index = try XCTUnwrap(draft.fields.lastIndex { $0.isHidden } ?? draft.fields.indices.last)
            draft.fields[index].value = " \u{A0}"
            XCTAssertNotNil(draft.problem(since: nil))
            draft.fields[index].value = "FR76 0000"
            XCTAssertNil(draft.problem(since: nil))
            let ids = try await store.create(draft)
            let item = try await store.item(try XCTUnwrap(ids.first))
            XCTAssertEqual(item.fields, [
                CustomField(label: draft.fields[index].label, value: "FR76 0000", hidden: draft.fields[index].isHidden),
            ])
            XCTAssertEqual(item.payload, .secureNote(SecureNote(content: "")))
            XCTAssertNil(item.expiresAt, "l'échéance se propose, elle ne s'invente pas")

            // Rangée, c'est une note : elle se modifie sans exiger de texte.
            let original = ItemDraft(item)
            var edited = original
            edited.fields[0].value = "FR76 1111"
            XCTAssertNil(edited.problem(since: original))
            try await store.update(item.id, with: edited, since: original)
            let updated = try await store.item(item.id)
            XCTAssertEqual(updated.fields.map(\.value), ["FR76 1111"])
        }
        // Les numéros sont masqués, sauf ceux que l'on donne à tout le monde.
        XCTAssertEqual(ItemDraft(new: .bankAccount).fields.filter(\.isHidden).map(\.label), ["IBAN"])
        XCTAssertEqual(ItemDraft(new: .contactDetails).fields.filter(\.isHidden).count, 0)
        // Une note ordinaire garde ses règles, et ses champs vides.
        var note = try draft(.secureNote, "Note")
        XCTAssertNotNil(note.problem(since: nil))
        note.fields = [FieldDraft(CustomField(label: "Code", value: "1")), FieldDraft(CustomField(label: "Vide", value: ""))]
        XCTAssertNil(note.problem(since: nil))
        let ids = try await store.create(note)
        let kept = try await store.item(try XCTUnwrap(ids.first))
        XCTAssertEqual(kept.fields.map(\.label), ["Code", "Vide"])
    }

    /// Une entrée venue d'ailleurs, incomplète, se renomme quand même.
    func testIncompleteEntryStaysEditable() throws {
        let item = newItem(vault: UUID(), title: "Vide", payload: .payment(Payment(holder: "Ada")))
        let original = ItemDraft(item)
        var draft = original
        draft.isFavorite = true
        XCTAssertNil(draft.problem(since: original))
        draft.title = "  "
        XCTAssertNotNil(draft.problem(since: original))

        // Le reste de son contenu se complète aussi ; ce qui était là ne se vide pas pour autant.
        draft = original
        var card = PaymentDraft(Payment(holder: "Ada"))
        card.holder = "Ada Lovelace"
        draft.content = .payment(card)
        XCTAssertNil(draft.problem(since: original))
        let login = ItemDraft(newItem(vault: UUID(), title: "Forum", payload: .login(Login(username: "ada"))))
        var edited = login
        var content = try XCTUnwrap(LoginDraft(newItem(vault: UUID(), title: "Forum", payload: .login(Login(username: "ada")))))
        content.username = "ada.l"
        edited.content = .login(content)
        XCTAssertNil(edited.problem(since: login))
        content.password = "p"
        edited.content = .login(content)
        content.password = ""
        var emptied = edited
        emptied.content = .login(content)
        XCTAssertNotNil(emptied.problem(since: edited))
    }

    /// Une copie en clair écrite pour un écran déjà fermé s'efface aussitôt.
    @MainActor
    func testCopiesDoNotOutliveTheirScreen() async throws {
        let store = try await openStore()
        try await store.add(title: "Banque", payload: .login(Login(password: "p")))
        let screen = ScreenPresence()
        let filter = ItemFilter(state: .active)
        let copy = try await store.writeCopy(for: screen) { try $0.exportPlaintext(format: .csv, filter: filter) }
        let file = try XCTUnwrap(copy).path
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.path))
        let folder = file.deletingLastPathComponent().deletingLastPathComponent()
        try await store.read { try $0.clearExports() }

        screen.left()
        let late = try await store.writeCopy(for: screen) { try $0.exportPlaintext(format: .csv, filter: filter) }
        XCTAssertNil(late)
        let left = try FileManager.default.contentsOfDirectory(atPath: folder.path).filter { $0.contains("export") }
        XCTAssertEqual(left, [])
        screen.came()
        let again = try await store.writeCopy(for: screen) { try $0.exportPlaintext(format: .csv, filter: filter) }
        XCTAssertNotNil(again)
    }

    /// Une passkey ou un document : ce qui l'entoure se modifie, jamais son contenu.
    func testFixedContent() throws {
        let passkey = Payload.passkey(Passkey(
            relyingParty: "a.fr", username: "ada", userHandle: SecretBytes(Data([1])), credentialId: Data([2]),
            privateKey: SecretBytes(Data([3]))
        ))
        var item = newItem(vault: UUID(), title: "a.fr", payload: passkey)
        let original = ItemDraft(item)
        var draft = original
        (draft.title, draft.notes) = ("Mon compte", "note")
        XCTAssertNil(draft.problem(since: original))
        XCTAssertTrue(try draft.apply(to: &item, since: original))
        XCTAssertEqual(item.title, "Mon compte")
        XCTAssertEqual(item.payload, passkey)
    }

    @MainActor
    func testKindChangedMeanwhile() async throws {
        let store = try await openStore()
        let id = try await store.add(title: "x", payload: .secureNote(SecureNote(content: "a")))
        let original = ItemDraft(try await store.item(id))
        var draft = original
        draft.content = .note("b")
        try await store.change { session in
            var item = try session.item(id: id)
            item.payload = .login(Login(password: "p"))
            _ = try session.saveItem(item: item)
        }
        do {
            try await store.update(id, with: draft, since: original)
            XCTFail("autre type")
        } catch { XCTAssertEqual(error as? ItemEditError, .kindChanged) }
    }

    /// Les clés refusées le sont avec le message du cœur, et rien n'est écrit.
    @MainActor
    func testRefusedKeys() async throws {
        let store = try await openStore()
        for draft in [
            try draft(.sshKey, "x") { $0 = .ssh(SshKeyDraft(privateKey: "pas une clé")) },
            try draft(.certificate, "x") { $0 = .certificate(CertificateDraft(pem: "pas un certificat")) },
        ] {
            XCTAssertNil(draft.problem(since: nil))
            do {
                try await store.create(draft)
                XCTFail("\(draft.kind)")
            } catch { XCTAssertTrue(error is KeyForgeError) }
        }
        let items = try await store.items(ItemListing(state: .all).query())
        XCTAssertEqual(items, [])
    }

    /// Une saisie gardée pendant un verrouillage ne s'enregistre pas coffre fermé ; rouvert, elle ne reporte
    /// que ce qui a changé.
    @MainActor
    func testEditingAcrossALock() async throws {
        let store = try await openStore()
        let id = try await store.add(title: "Banque", payload: .login(Login(username: "ada", password: "x")))
        let original = ItemDraft(try await store.item(id))
        var draft = original
        draft.notes = "IBAN"
        store.lock()
        do {
            try await store.update(id, with: draft, since: original)
            XCTFail("enregistrée coffre fermé")
        } catch let error as KeyForgeError {
            XCTAssertEqual(error.code, .locked)
        }
        let isOpen = await store.unlock()
        XCTAssertTrue(isOpen)
        try await store.change { _ = try $0.setFolder(ids: [id], folder: "Argent") }
        try await store.update(id, with: draft, since: original)
        let saved = try await store.item(id)
        XCTAssertEqual(saved.notes, "IBAN")
        XCTAssertEqual(saved.folder, "Argent", "changé entre-temps, il reste")
    }

    /// Un export de Google Authenticator donne une entrée par code.
    @MainActor
    func testExportGivesOneEntryPerCode() async throws {
        let store = try await openStore()
        let two: SecretString = "otpauth-migration://offline?data=CjEKCkhlbGxvId6tvu8SGEV4YW1wbGU6YWxpY2VAZ29vZ2xlLmNvbRoHRXhhbXBsZTACCjEKCkhlbGxvId6tvu8SGEV4YW1wbGU6YWxpY2VAZ29vZ2xlLmNvbRoHRXhhbXBsZTAC"
        var draft = try draft(.otp) { $0 = .otp(OtpDraft(text: two)) }
        XCTAssertNil(draft.problem(since: nil))
        draft.tags = ["importé"]
        let ids = try await store.create(draft)
        XCTAssertEqual(ids.count, 2)
        var listing = ItemListing()
        listing.codes = true
        let items = try await store.items(listing.query())
        XCTAssertEqual(items.map(\.title), ["Example", "Example"])
        XCTAssertEqual(items.map(\.tags), [["importé"], ["importé"]])
        // Coffre fermé, depuis le générateur ou un lien : l'entrée s'y range quand même.
        store.lock()
        await eventually("fermé") { store.phase == .closed }
        try await store.create(try self.draft(.secureNote, "Fermée") { $0 = .note("x") })
        XCTAssertEqual(store.phase, .closed)
    }

    func testCardNumbers() {
        var card = PaymentDraft()
        card.number = "4242 4242 4242 4242"
        XCTAssertFalse(card.looksMistyped)
        card.number = "4242 4242 4242 4243"
        XCTAssertTrue(card.looksMistyped)
        card.number = "42"
        XCTAssertFalse(card.looksMistyped, "encore en cours de frappe")
        card.year = 2019
        XCTAssertEqual(card.years(from: Date(timeIntervalSince1970: 1_800_000_000)).prefix(2), [2019, 2027])
    }

    // MARK: Codes de secours

    @MainActor
    func testRecoveryCodes() async throws {
        let store = try await openStore()
        var codes = RecoveryDraft()
        codes.list = "aaaa\nbbbb\ncccc"
        let ids = try await store.create(try draft(.recovery, "GitHub") { $0 = .recovery(codes) })
        let id = try XCTUnwrap(ids.first)
        func used() async throws -> [Bool] {
            guard case .recovery(let codes) = try await store.item(id).payload else { return [] }
            return codes.codes.map { $0.usedAt != nil }
        }
        let first = try await store.takeRecoveryCode(of: id)
        XCTAssertEqual(first, "aaaa")
        try await store.setRecoveryCode(2, "cccc", of: id, isUsed: true)
        try await store.setRecoveryCode(2, "cccc", of: id, isUsed: true)
        var state = try await used()
        XCTAssertEqual(state, [true, false, true])
        try await store.setRecoveryCode(0, "aaaa", of: id, isUsed: false)
        state = try await used()
        XCTAssertEqual(state, [false, false, true])
        let versions = try await store.revisions(of: id)
        XCTAssertEqual(versions, [], "cocher et décocher ne prennent pas de place dans l'historique")
        do {
            try await store.setRecoveryCode(1, "autre", of: id, isUsed: true)
            XCTFail("ce n'est plus le même code")
        } catch { XCTAssertEqual(error as? ItemEditError, .codesChanged) }

        // La liste retouchée garde les codes cochés.
        let original = ItemDraft(try await store.item(id))
        var draft = original
        guard case .recovery(var list) = draft.content else { return XCTFail("type") }
        list.list = "cccc\ndddd"
        draft.content = .recovery(list)
        try await store.update(id, with: draft, since: original)
        state = try await used()
        XCTAssertEqual(state, [true, false])
    }

    // MARK: Lister

    @MainActor
    func testListing() async throws {
        let store = try await openStore()
        let work = try await store.createVault(VaultDetails(name: "Travail"))
        let bank = try await store.add(
            title: "Banque", payload: .login(Login(password: "p", otp: "JBSWY3DPEHPK3PXP")), isFavorite: true
        )
        let note = try await store.add(title: "Note", payload: .secureNote(SecureNote(content: "x")), to: work)
        try await store.setFolder("Maison/Clés", of: [note])
        try await store.addTag("famille", to: [note, bank])
        let old = try await store.add(title: "Vieux", payload: .secureNote(SecureNote(content: "x")))
        try await store.setArchived([old], true)

        var facets = try await store.facets(.active)
        XCTAssertEqual(facets.count, 2)
        XCTAssertEqual(facets.orderedKinds, [.login, .secureNote])
        XCTAssertEqual([facets.favorites, facets.codes], [1, 1])
        XCTAssertEqual(facets.tags, ["famille"])
        XCTAssertEqual(facets.folders, ["Maison", "Maison/Clés"])

        func titles(_ text: String = "", _ change: (inout ItemListing) -> Void) async throws -> [String] {
            var listing = ItemListing()
            change(&listing)
            return try await store.items(listing.query(text)).map(\.title)
        }
        var found = try await titles { $0.vault = work }
        XCTAssertEqual(found, ["Note"])
        found = try await titles { $0.folder = "Maison" }
        XCTAssertEqual(found, ["Note"])
        found = try await titles { $0.folder = "" }
        XCTAssertEqual(found, ["Banque"])
        found = try await titles { $0.codes = true }
        XCTAssertEqual(found, ["Banque"])
        found = try await titles { $0.state = .archived }
        XCTAssertEqual(found, ["Vieux"])
        found = try await titles("fam") { $0.favorites = true }
        XCTAssertEqual(found, ["Banque"])

        // L'étiquette et le coffre disparaissent : le filtre aussi, au lieu d'une liste vide.
        var listing = ItemListing(vault: work, tag: "famille")
        XCTAssertTrue(listing.isFiltered)
        XCTAssertEqual(listing.summary(vaults: store.vaults), "Travail · famille")
        try await store.removeTag("famille", from: [note, bank])
        try await store.deleteVault(work)
        facets = try await store.facets(.active)
        listing.forgetMissing(in: facets, vaults: store.vaults.map(\.id))
        XCTAssertFalse(listing.isFiltered)
        let copy = try await store.duplicate(bank)
        let title = try await store.item(copy).title
        XCTAssertEqual(title, "Banque (copie)")
    }

    /// Un dossier ou une étiquette se renomme et se supprime partout, sans perdre d'entrée.
    @MainActor
    func testLabels() async throws {
        let store = try await openStore()
        let work = try await store.createVault(VaultDetails(name: "Travail"))
        func note(_ title: String, _ folder: String, to vault: UUID? = nil) async throws -> UUID {
            let id = try await store.add(title: title, payload: .secureNote(SecureNote(content: "x")), to: vault)
            try await store.setFolder(folder, of: [id])
            return id
        }
        func labels() async throws -> [EntryLabel] { try await store.read { try $0.entryLabels() } }
        func label(_ name: String) async throws -> EntryLabel {
            let found = try await labels().first { $0.name == name }
            return try XCTUnwrap(found, name)
        }
        let top = try await note("A", "Travail"), below = try await note("B", "Travail/Clients", to: work)
        let other = try await note("C", "Travaux"), thrown = try await note("D", "Travail/Clients")
        try await store.addTag("Équipe", to: [top, below, thrown])
        try await store.addTag("groupe", to: [other])
        try await store.setArchived([top], true)
        try await store.trash([thrown])

        var all = try await labels()
        XCTAssertEqual(all.map(\.name), ["Travail", "Travail/Clients", "Travaux", "Équipe", "groupe"])
        XCTAssertEqual(all.map(\.shortName), ["Travail", "Clients", "Travaux", "Équipe", "groupe"])
        XCTAssertEqual(all.map(\.depth), [0, 1, 0, 0, 0])
        XCTAssertEqual(all[0].contents, "1 entrée, 1 archivée, 1\u{A0}à\u{A0}la\u{A0}corbeille")
        XCTAssertEqual(all[0].total, 3)

        // Un nom déjà pris prévient, sans casse ni accents ; le sien, ou un nom qu'il contient, non.
        let (work0, clients, team) = (all[0], all[1], all[3])
        XCTAssertEqual(work0.merging(into: " travaux/ ", among: all)?.name, "Travaux")
        XCTAssertEqual(clients.merging(into: "Travail", among: all)?.name, "Travail")
        XCTAssertEqual(team.merging(into: "Groupe", among: all)?.name, "groupe")
        for free in ["TRAVAIL", "Travail/Clients", "Bureau", "Équipe", ""] {
            XCTAssertNil(work0.merging(into: free, among: all), free)
        }
        XCTAssertEqual(work0.tidied(" Bureau / Paris /"), "Bureau/Paris")
        XCTAssertEqual(team.tidied(" a/b "), "a/b")
        XCTAssertTrue(work0.deletionNote(among: all).contains("ses entrées et ses sous-dossiers sortent"))
        XCTAssertTrue(clients.deletionNote(among: all).contains("ses entrées remontent dans «\u{A0}Travail\u{A0}»"))
        XCTAssertTrue(team.deletionNote(among: all).contains("retirée de 3 entrées"))
        XCTAssertTrue(all.allSatisfy { $0.deletionNote(among: all).hasPrefix("Aucune entrée n'est effacée") })

        let revision = store.revision
        try await store.rename(work0, to: "Bureau")
        XCTAssertGreaterThan(store.revision, revision)
        try await store.rename(team, to: "Groupe")
        all = try await labels()
        XCTAssertEqual(all.filter { $0.kind == .folder }.map(\.name), ["Bureau", "Bureau/Clients", "Travaux"])
        XCTAssertEqual(all.filter { $0.kind == .tag }.map(\.total), [4])
        try await store.delete(try await label("Bureau"))
        try await store.delete(try XCTUnwrap(all.last))
        all = try await labels()
        XCTAssertEqual(all.map(\.name), ["Clients", "Travaux"])
        do {
            try await store.rename(work0, to: "Ailleurs")
            XCTFail("Il n'existe plus")
        } catch { XCTAssertEqual((error as? KeyForgeError)?.code, .notFound) }

        // Le cœur réunit « Cœur » et « Coeur » : la question vient avant.
        let heart = EntryLabel(kind: .tag, summary: LabelSummary(name: "Cœur", active: 1, archived: 0, trashed: 0))
        XCTAssertEqual(team.merging(into: "COEUR", among: [heart])?.name, "Cœur")
        // Supprimer « Travail » fait remonter « Clients » jusqu'à un autre « Clients ».
        let root = EntryLabel(kind: .folder, summary: LabelSummary(name: "Clients", active: 1, archived: 0, trashed: 0))
        XCTAssertTrue(work0.deletionNote(among: [work0, clients, root]).contains("«\u{A0}Clients\u{A0}» existe déjà"))
        XCTAssertFalse(work0.deletionNote(among: [work0, clients]).contains("existe déjà"))

        let kept = try await store.items(ItemListing(state: .all).query())
        XCTAssertEqual(kept.map(\.title), ["A", "B", "C", "D"])
        XCTAssertEqual(kept.map(\.folder), ["", "Clients", "Travaux", "Clients"])
    }

    /// Le dossier des messages reçus n'est pas à ranger : sans lui, ils ne se retrouveraient plus.
    @MainActor
    func testReceivedMessagesKeepTheirFolder() async throws {
        let store = try await openStore()
        let id = try await store.add(title: "Reçu", payload: .secureNote(SecureNote(content: "x")))
        let other = try await store.add(title: "Autre", payload: .secureNote(SecureNote(content: "y")))
        try await store.setFolder(Inbox.folder, of: [id])
        try await store.setFolder("Perso", of: [other])
        try await store.setArchived([id], true)
        let labels = try await store.read { try $0.entryLabels() }
        XCTAssertEqual(labels.map(\.name), ["Perso"])
        for name in ["messages recus", " Messages reçus / x "] {
            XCTAssertTrue(labels[0].isReserved(name), name)
            do {
                try await store.rename(labels[0], to: name)
                XCTFail(name)
            } catch { XCTAssertEqual((error as? KeyForgeError)?.code, .refused) }
        }
        XCTAssertFalse(labels[0].isReserved("Messages reçus hier"))
        let waiting = try await store.items(Inbox.query)
        XCTAssertEqual(waiting.map(\.title), ["Reçu"])
    }

    func testSearchSortsByRelevance() {
        XCTAssertEqual(ItemListing().query().sort, .title)
        XCTAssertEqual(ItemListing().query(" ban ").sort, .relevance)
        XCTAssertEqual(ItemListing().query(" ban ").text, "ban")
        XCTAssertEqual(ItemListing(sort: .expiry).query("ban").sort, .expiry)
        XCTAssertFalse(ItemListing(state: .trashed, sort: .updated).isFiltered)
    }

    /// La puce « Tout » garde le coffre, dont elle affiche le compte, et l'ordre.
    func testEverythingKeepsTheVault() {
        let vault = UUID()
        let listing = ItemListing(state: .archived, vault: vault, kind: .login, tag: "a", folder: "b", favorites: true, codes: true, sort: .updated)
        XCTAssertEqual(listing.everything, ItemListing(state: .archived, vault: vault, sort: .updated))
        XCTAssertEqual(listing.everything.everything, listing.everything)
    }

    /// Ce que la liste copie : le secret annoncé, et rien s'il est vide.
    func testCopyFromTheList() throws {
        let filled: [Payload] = [
            .login(Login(password: "p")), .payment(Payment(number: "4242")),
            .apiSecret(ApiSecret(name: "A", value: "v")), .secureNote(SecureNote(content: "n")),
        ]
        XCTAssertEqual(filled.map(\.copied), ["p", "4242", "v", "n"])
        XCTAssertTrue(filled.allSatisfy { $0.kind.copying != nil })
        let empty: [Payload] = [
            .login(Login()), .payment(Payment()), .apiSecret(ApiSecret(name: "A", value: "")), .secureNote(SecureNote(content: "")),
        ]
        XCTAssertTrue(empty.allSatisfy { $0.copied == nil })
        // Un code de secours copié d'ici ne serait pas coché.
        let codes = Payload.recovery(RecoveryCodes(service: "", codes: [RecoveryCode(code: "a")]))
        XCTAssertNil(codes.copied)
        XCTAssertNil(codes.kind.copying)
    }

    // MARK: Documents

    /// La copie de travail en clair ne survit ni à son effacement, ni au verrouillage.
    @MainActor
    func testDocuments() async throws {
        let store = try await openStore()
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let first = folder.appendingPathComponent("bail.txt"), second = folder.appendingPathComponent("bail 2.txt")
        try Data("un".utf8).write(to: first)
        try Data("deux".utf8).write(to: second)
        let home = try XCTUnwrap(store.vaults.first?.id)
        let id = try await store.change {
            try $0.addDocument(file: first, document: NewDocument(vault: home, mime: "text/plain", fileName: "bail.txt"))
        }
        let before = try await store.item(id)
        try await store.change { _ = try $0.replaceDocument(id: id, file: second, fileName: "bail 2.txt", mime: "text/plain") }
        try await store.read { try $0.verifyDocument(id: id) }
        let after = try await store.item(id)
        XCTAssertEqual(before.changes(to: after).map(\.label), ["Fichier", "Taille"])

        let copy = try await store.read { try $0.exportDocument(id: id) }
        XCTAssertEqual(try String(contentsOf: copy, encoding: .utf8), "deux")
        try await store.read { try $0.clearExports() }
        XCTAssertFalse(FileManager.default.fileExists(atPath: copy.path))

        let versions = try await store.revisions(of: id)
        let version = try XCTUnwrap(versions.first).id
        let old = try await store.read { try $0.exportDocumentVersion(revision: version) }
        XCTAssertEqual(try String(contentsOf: old, encoding: .utf8), "un")
        store.lock()
        await eventually("copie effacée au verrouillage") { !FileManager.default.fileExists(atPath: old.path) }
    }

    // MARK: Comparer

    func testComparison() {
        var old = newItem(vault: UUID(), title: "Banque", payload: .login(Login(
            username: "ada", password: "ancien", urls: ["a.fr", "b.fr"], otp: "JBSWY3DPEHPK3PXP"
        )))
        old.notes = "note"
        var new = old
        XCTAssertEqual(old.changes(to: new), [])
        new.favorite = true
        XCTAssertEqual(old.changes(to: new), [], "le favori n'est pas une version")
        new.title = "Ma banque"
        new.notes = ""
        new.payload = .login(Login(username: "ada", password: "neuf", urls: ["a.fr"], otp: "ABCDEFGHABCDEFGH"))
        let changes = old.changes(to: new)
        XCTAssertEqual(changes.map(\.label), ["Titre", "Mot de passe", "Code de validation", "Site web", "Notes"])
        XCTAssertEqual(changes.map(\.before), ["Banque", "ancien", "", "b.fr", "note"])
        XCTAssertEqual(changes.map(\.after), ["Ma banque", "neuf", "", nil, nil])
        XCTAssertEqual(changes.map(\.kind), [.text, .password, .code, .text, .text])

        let codes = newItem(vault: UUID(), title: "x", payload: .recovery(RecoveryCodes(service: "", codes: [RecoveryCode(code: "a")])))
        var used = codes
        used.payload = .recovery(RecoveryCodes(service: "", codes: [RecoveryCode(code: "a", usedAt: Date())]))
        XCTAssertEqual(codes.changes(to: used), [])

        let file = newItem(vault: UUID(), title: "x", payload: .document(Document(file: UUID(), fileName: "a.pdf", mime: "m", size: 1)))
        var other = file
        other.payload = .document(Document(file: UUID(), fileName: "a.pdf", mime: "m", size: 1))
        XCTAssertEqual(file.changes(to: other).map(\.label), ["Fichier"])
    }

    // MARK: Certificat d'essai, sans aucun usage réel

    private static let certificateKey: SecretString = """
        -----BEGIN PRIVATE KEY-----
        MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg1uAUTU8jmPY39Mag
        usqsGFv2CKmw6YWgjA7ygoLwbyShRANCAATUOncbCMZXX6DQJEBe9GP8qpuNZYuT
        Rw1d3yvf5K5az0b4e3uHR0tnfji8rAtdPA4HWHdC65njEiBg0Zv+L+UZ
        -----END PRIVATE KEY-----
        """

    private static let certificate = """
        -----BEGIN CERTIFICATE-----
        MIIBgTCCASegAwIBAgIUcrvv4FITN0DL43xkc+WIyBsg/U4wCgYIKoZIzj0EAwIw
        FTETMBEGA1UEAwwKZXhlbXBsZS5mcjAgFw0yNjEyMjMyMDEzNDJaGA8yMTI2MTEy
        OTIwMTM0MlowFTETMBEGA1UEAwwKZXhlbXBsZS5mcjBZMBMGByqGSM49AgEGCCqG
        SM49AwEHA0IABNQ6dxsIxldfoNAkQF70Y/yqm41li5NHDV3fK9/krlrPRvh7e4dH
        S2d+OLysC108DgdYd0LrmeMSIGDRm/4v5RmjUzBRMB0GA1UdDgQWBBQ1qaWL2J6A
        oHwJQiKy73991TialDAfBgNVHSMEGDAWgBQ1qaWL2J6AoHwJQiKy73991TialDAP
        BgNVHRMBAf8EBTADAQH/MAoGCCqGSM49BAMCA0gAMEUCIEuufVKLHfuTIuUiTI2p
        vgXEm6375EeNR8rrKitFsy53AiEA5RVy8bPX3RI9w4dhSFUUeQkUePzxfmyDTYNA
        vLFXysA=
        -----END CERTIFICATE-----
        """
}
