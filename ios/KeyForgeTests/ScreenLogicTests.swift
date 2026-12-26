import XCTest
@testable import KeyForge

/// Ce que les écrans décident sans rien dessiner : l'éditeur, la fiche, le générateur, l'envoi, le
/// transfert. Contre le vrai cœur.
final class ScreenLogicTests: XCTestCase {
    // MARK: Éditeur

    private let vault = UUID()

    private func entry(_ login: Login) -> Item {
        var item = newItem(vault: vault, title: "Banque", payload: .login(login))
        item.notes = "note"
        item.tags = ["travail"]
        item.folder = "A/B"
        item.fields = [CustomField(label: "Agence", value: "0042")]
        item.expiresAt = Date(timeIntervalSince1970: 1_900_000_000)
        return item
    }

    func testUntouchedDraftChangesNothing() throws {
        let item = entry(Login(username: " ada ", password: "é", urls: ["a.fr", "b.fr"], otp: "illisible"))
        let draft = try XCTUnwrap(LoginDraft(item))
        var saved = item
        XCTAssertTrue(draft.apply(to: &saved, since: draft))
        XCTAssertEqual(saved, item)
        XCTAssertTrue(draft.canBeSaved(since: draft), "un ancien code illisible n'empêche pas d'enregistrer")
    }

    /// Un autre appareil a changé l'entrée pendant la saisie : seuls les champs touchés ici sont écrits.
    func testOnlyEditedFieldsAreWritten() throws {
        let item = entry(Login(username: "ada", password: "ancien", urls: ["a.fr"], otp: "JBSWY3DPEHPK3PXP"))
        let original = try XCTUnwrap(LoginDraft(item))
        var draft = original
        draft.password = "neuf"
        draft.urls = ["a.fr", "  ", " b.fr "]

        var fresh = item
        fresh.title = "Ma banque"
        fresh.tags = ["travail", "famille"]
        fresh.payload = .login(Login(username: "ada@b.fr", password: "ancien", urls: ["a.fr"], otp: "ABCDEFGHABCDEFGH"))
        XCTAssertTrue(draft.apply(to: &fresh, since: original))
        XCTAssertEqual(fresh.title, "Ma banque")
        XCTAssertEqual(fresh.tags, ["travail", "famille"])
        XCTAssertEqual(fresh.fields, item.fields)
        XCTAssertEqual(fresh.payload, .login(Login(
            username: "ada@b.fr", password: "neuf", urls: ["a.fr", "b.fr"], otp: "ABCDEFGHABCDEFGH"
        )))
    }

    /// Pour Swift, « é » d'un caractère ou de deux est le même texte ; pour un site, non.
    func testPasswordsAreComparedByteByByte() throws {
        let original = try XCTUnwrap(LoginDraft(entry(Login(password: "\u{E9}"))))
        var draft = original
        draft.password = "e\u{301}"
        XCTAssertNotEqual(draft, original)
        var item = entry(Login(password: "\u{E9}"))
        XCTAssertTrue(draft.apply(to: &item, since: original))
        guard case .login(let login) = item.payload else { return XCTFail("type") }
        XCTAssertEqual(Array(login.password.value.utf8), Array("e\u{301}".utf8))
    }

    func testOtherKindsAreNeverEdited() {
        let note = newItem(vault: vault, title: "Note", payload: .secureNote(SecureNote(content: "secret")))
        XCTAssertNil(LoginDraft(note))
        // Devenue une note pendant la saisie, l'entrée n'est pas touchée.
        var changed = note
        var draft = LoginDraft(title: "x")
        draft.password = "y"
        XCTAssertFalse(draft.apply(to: &changed, since: LoginDraft()))
        XCTAssertEqual(changed, note)
    }

    /// Le nom d'un champ tient sur une ligne, même après la touche Retour ou un collage.
    func testFieldNamesStayOnOneLine() {
        var field = FieldDraft()
        field.label = "Numéro\n"
        XCTAssertEqual(field.label, "Numéro")
        field.label = "Numéro\r\nde la pièce\n"
        XCTAssertEqual(field.label, "Numéro de la pièce")
        field.label = "Numéro  de "
        XCTAssertEqual(field.label, "Numéro  de ")
    }

    func testWhatCanBeSaved() {
        let blank = LoginDraft()
        XCTAssertFalse(blank.canBeSaved(since: blank))
        XCTAssertFalse(LoginDraft(title: "Banque").canBeSaved(since: blank), "ni mot de passe ni code")
        XCTAssertFalse(LoginDraft(title: "  ", password: "x").canBeSaved(since: blank))
        XCTAssertTrue(LoginDraft(title: "Banque", password: "x").canBeSaved(since: blank))
        XCTAssertTrue(LoginDraft(title: "Banque", otp: "jbsw y3dp ehpk 3pxp").canBeSaved(since: blank))
        for text: SecretString in ["pas un code", "otpauth://totp/x", "https://exemple.fr"] {
            let draft = LoginDraft(title: "Banque", password: "x", otp: text)
            XCTAssertFalse(draft.canBeSaved(since: blank))
            XCTAssertNotNil(draft.codeProblem(since: blank))
            XCTAssertNil(draft.code)
        }
    }

    /// Une clé secrète nue prend le nom de l'entrée ; un lien complet garde les siens.
    func testCodesAreNamed() throws {
        func code(_ draft: LoginDraft) throws -> OtpDetails {
            guard case .login(let login) = draft.payload else { throw XCTSkip("type") }
            return try readOtp(text: XCTUnwrap(login.otp))
        }
        let bare = try code(LoginDraft(title: "Café : à côté", username: "ada@b.fr", otp: "JBSWY3DPEHPK3PXP"))
        XCTAssertEqual(bare.issuer, "Café : à côté")
        XCTAssertEqual(bare.account, "ada@b.fr")
        let link: SecretString = "otpauth://totp/ACME:john?secret=JBSWY3DPEHPK3PXP&issuer=ACME&digits=8&period=60&algorithm=SHA256"
        let named = try code(LoginDraft(title: "Banque", username: "ada", otp: link))
        XCTAssertEqual([named.issuer, named.account], ["ACME", "john"])
        XCTAssertEqual(named.digits, 8)
        XCTAssertEqual(named.period, 60)
        // Le même code, avec ou sans nom.
        XCTAssertEqual(try otpCode(text: bare.uri), try otpCode(text: "JBSWY3DPEHPK3PXP"))
    }

    /// Les réglages qu'un site donne à côté de sa clé entrent dans le lien rangé ; sans eux, rien ne change.
    func testCodeSettings() throws {
        let key: SecretString = "jbsw y3dp ehpk 3pxp"
        XCTAssertEqual(try CodeSettings().link(for: key), key)
        XCTAssertEqual(CodeSettings().summary, "SHA-1 · 6\u{A0}chiffres · 30\u{A0}s")
        XCTAssertEqual(try readOtp(text: key).summary, CodeSettings().summary)

        let slow = CodeSettings(algorithm: .sha256, digits: 8, period: "60")
        let link: SecretString = "otpauth://totp/?secret=JBSWY3DPEHPK3PXP&algorithm=SHA256&digits=8&period=60"
        XCTAssertEqual(try otpCode(text: slow.link(for: key)), try otpCode(text: link))
        XCTAssertEqual(try readOtp(text: slow.link(for: key)).summary, slow.summary)
        XCTAssertEqual(slow.summary, "SHA-256 · 8\u{A0}chiffres · 60\u{A0}s")
        // Un lien garde les siens, et ne montre pas ceux-ci.
        XCTAssertEqual(try slow.link(for: link), link)
        XCTAssertTrue(CodeSettings.apply(to: key))
        XCTAssertFalse(CodeSettings.apply(to: link) || CodeSettings.apply(to: " "))

        let counter = CodeSettings(isCounter: true, counter: "7")
        let details = try readOtp(text: counter.link(for: key))
        XCTAssertNil(details.period)
        XCTAssertTrue(details.uri.value.contains("counter=7"))
        XCTAssertEqual(details.summary, "SHA-1 · 6\u{A0}chiffres · à compteur")
        XCTAssertTrue(try readOtp(text: "steam://JBSWY3DPEHPK3PXP").summary.contains("5\u{A0}caractères"))
    }

    /// Un réglage refusé se dit et empêche d'enregistrer, dans les deux éditeurs ; accepté, il se range.
    func testCodeSettingsInTheEditors() throws {
        let key: SecretString = "JBSWY3DPEHPK3PXP"
        var draft = LoginDraft(title: "Banque", username: "ada", otp: key)
        var otp = try XCTUnwrap(ItemDraft(new: .otp))
        otp.title = "Banque"
        for bad in ["", "4", "301", "x"] {
            draft.codeSettings.period = bad
            XCTAssertEqual(draft.codeProblem(since: LoginDraft()), "La période va de 5 à 300 secondes.")
            otp.content = .otp(OtpDraft(text: key, settings: draft.codeSettings))
            XCTAssertNotNil(otp.problem(since: nil))
        }
        draft.codeSettings = CodeSettings(isCounter: true, counter: "-1")
        XCTAssertFalse(draft.canBeSaved(since: LoginDraft()))

        draft.codeSettings = CodeSettings(algorithm: .sha512, digits: 7, period: "45")
        XCTAssertTrue(draft.canBeSaved(since: LoginDraft()))
        otp.content = .otp(OtpDraft(text: key, account: "ada", settings: draft.codeSettings))
        XCTAssertNil(otp.problem(since: nil))
        guard case .login(let login) = draft.payload, case .otp(let alone) = try otp.items(in: vault).first?.payload
        else { return XCTFail("type") }
        for text in [try XCTUnwrap(login.otp), alone.uri] {
            let stored = try readOtp(text: text)
            XCTAssertEqual(stored.summary, "SHA-512 · 7\u{A0}chiffres · 45\u{A0}s")
            XCTAssertEqual([stored.issuer, stored.account], ["Banque", "ada"])
        }

        // Une clé importée seule se règle sans être retapée ; sans réglage, elle reste telle quelle.
        var item = newItem(vault: vault, title: "Banque", payload: .login(Login(username: "ada", password: "p", otp: key)))
        let original = try XCTUnwrap(LoginDraft(item))
        var edited = original
        XCTAssertTrue(edited.apply(to: &item, since: original))
        XCTAssertEqual(LoginDraft(item)?.otp, key)
        edited.codeSettings.digits = 8
        XCTAssertTrue(edited.apply(to: &item, since: original))
        XCTAssertEqual(LoginDraft(item)?.code?.digits, 8)
        XCTAssertEqual(item.displayFields().map(\.label), ["Identifiant", "Mot de passe", "Code de validation", "Réglages du code"])
        // Un QR code apporte les siens.
        edited.takeCode(key)
        XCTAssertEqual(edited.codeSettings, CodeSettings())
    }

    /// Google Authenticator exporte ses codes dans un seul QR code : un seul se prend, plusieurs se disent.
    func testScannedCodes() {
        var draft = LoginDraft(title: "Banque")
        draft.takeCode("otpauth-migration://offline?data=CjEKCkhlbGxvId6tvu8SGEV4YW1wbGU6YWxpY2VAZ29vZ2xlLmNvbRoHRXhhbXBsZTAC")
        XCTAssertEqual(draft.code?.account, "alice@google.com")
        XCTAssertTrue(draft.canBeSaved(since: LoginDraft()))
        let two: SecretString = "otpauth-migration://offline?data=CjEKCkhlbGxvId6tvu8SGEV4YW1wbGU6YWxpY2VAZ29vZ2xlLmNvbRoHRXhhbXBsZTACCjEKCkhlbGxvId6tvu8SGEV4YW1wbGU6YWxpY2VAZ29vZ2xlLmNvbRoHRXhhbXBsZTAC"
        draft.takeCode(two)
        XCTAssertEqual(draft.otp, two)
        XCTAssertFalse(draft.canBeSaved(since: LoginDraft()))
        draft.takeCode("JBSWY3DPEHPK3PXP")
        XCTAssertEqual(draft.otp, "JBSWY3DPEHPK3PXP")
    }

    /// Du formulaire à la base, et retour.
    func testNewEntryRoundTrip() throws {
        let keeper = try FakeDevice(self).launch()
        try keeper.open(.create, with: .none)
        var draft = LoginDraft.forged()
        XCTAssertEqual(draft.password.value.count, 20)
        draft.title = "Forum"
        draft.urls = [" https://www.forum.fr/x ", ""]
        let item = newItem(vault: try keeper.use(.none) { try $0.firstVault() }, title: draft.title, payload: draft.payload)
        let saved = try keeper.use(.entries) { session in
            _ = try session.saveItem(item: item)
            return try session.item(id: item.id)
        }
        var again = try XCTUnwrap(LoginDraft(saved))
        XCTAssertEqual(again.password, draft.password)
        XCTAssertEqual(again.urls, ["https://www.forum.fr/x"])
        again.isFavorite = true
        var fresh = saved
        XCTAssertTrue(again.apply(to: &fresh, since: try XCTUnwrap(LoginDraft(saved))))
        XCTAssertTrue(fresh.favorite)
    }

    // MARK: Fiche

    /// Chaque type d'entrée montre tout ce qu'il contient, et masque ses secrets.
    func testEveryKindIsShown() throws {
        let day = Date(timeIntervalSince1970: 1_900_000_000)
        let cases: [(Payload, shown: [String], secrets: [String])] = [
            (.login(Login(username: "ada", password: "p1", urls: ["a.fr", "b.fr"])), ["ada", "a.fr", "b.fr"], ["p1"]),
            (.secureNote(SecureNote(content: "contenu")), [], ["contenu"]),
            (.apiSecret(ApiSecret(name: "CLE", value: "v", service: "Stripe", environment: "test", rotateEveryDays: 90)),
             ["CLE", "Stripe", "test", "Tous les 90 jours"], ["v"]),
            (.sshKey(SshKey(algorithm: "ssh-ed25519", publicKey: "AAAA", privateKey: "pem", passphrase: "mots", fingerprint: "SHA256:x")),
             ["ssh-ed25519", "AAAA", "SHA256:x"], ["pem", "mots"]),
            (.certificate(Certificate(pem: "PEM", privateKey: "cle", subject: "CN=a", issuer: "CN=b", fingerprint: "ff", notAfter: day)),
             ["PEM", "CN=a", "CN=b", "ff"], ["cle"]),
            (.recovery(RecoveryCodes(service: "GitHub", codes: [RecoveryCode(code: "a1"), RecoveryCode(code: "b2", usedAt: day)])),
             ["GitHub"], ["a1", "b2"]),
            (.document(Document(file: UUID(), fileName: "bail.pdf", mime: "application/pdf", size: 1000)),
             ["bail.pdf", "application/pdf"], []),
            (.payment(Payment(holder: "Ada", number: "4242", expiryMonth: 3, expiryYear: 2030, securityCode: "123", pin: "0000")),
             ["Ada", "03/2030"], ["4242", "123", "0000"]),
            (.passkey(Passkey(relyingParty: "a.fr", username: "ada", userHandle: SecretBytes(Data([1])),
                              credentialId: Data([2]), privateKey: SecretBytes(Data([3])))), ["a.fr", "ada"], []),
        ]
        for (payload, shown, secrets) in cases {
            var item = newItem(vault: vault, title: "x", payload: payload)
            item.notes = "mes notes"
            item.tags = ["un", "deux"]
            item.fields = [CustomField(label: "Caché", value: "c1"), CustomField(label: "Clair", value: "c2", hidden: false)]
            let fields = item.displayFields()
            XCTAssertEqual(fields.map(\.id), Array(fields.indices))
            let hidden = fields.filter { $0.kind == .secret || $0.kind == .password }.map(\.value.value)
            let clear = fields.filter { $0.kind == .text }.map(\.value.value)
            XCTAssertEqual(hidden, secrets + ["c1"], payload.kind.label)
            for text in shown + ["c2", "mes notes", "un, deux"] { XCTAssertTrue(clear.contains(text), "\(payload.kind) : \(text)") }
            XCTAssertFalse(payload.kind.symbol.isEmpty)
        }
    }

    func testCodesAndIdentities() throws {
        let otp = newItem(vault: vault, title: "x", payload: .otp(Otp(uri: "otpauth://totp/ACME:john?secret=JBSWY3DPEHPK3PXP&issuer=ACME")))
        XCTAssertEqual(otp.displayFields().map(\.kind), [.text, .text, .code, .text])
        XCTAssertEqual(otp.displayFields().prefix(2).map(\.value.value), ["ACME", "john"])
        // Le secret du code n'est montré nulle part.
        XCTAssertFalse(otp.displayFields().contains { $0.value.value.contains("JBSWY") })

        let broken = newItem(vault: vault, title: "x", payload: .login(Login(password: "p", otp: "illisible")))
        XCTAssertEqual(broken.displayFields().map(\.kind), [.password, .code])

        let missing = UUID()
        let reference = newItem(vault: vault, title: "x", payload: .identity(IdentityRef(identity: missing)))
        XCTAssertEqual(reference.displayFields().first?.value, "Absente de cet appareil")
        XCTAssertEqual(reference.displayFields().last?.value, SecretString(missing.uuidString))
    }

    /// Une clé d'API dit de quel projet elle est, avant son environnement.
    func testProjectIsNamed() {
        let id = UUID()
        let secret = ApiSecret(name: "CLE", value: "v", service: "Stripe", project: id, environment: "production")
        let item = newItem(vault: vault, title: "x", payload: .apiSecret(secret))
        XCTAssertEqual(
            item.displayFields(project: "Boutique").map(\.label), ["Nom", "Valeur", "Service", "Projet", "Environnement"]
        )
        XCTAssertFalse(item.displayFields().contains { $0.label == "Projet" }, "un projet inconnu ne se nomme pas")
        guard case .api(let draft) = ItemDraft(item).content else { return XCTFail("clé d'API") }
        XCTAssertEqual(draft.project, id)
    }

    /// Un code se donne en un lien complet ; à compteur, il ne se copie pas.
    func testCodeToHandOver() throws {
        func link(_ payload: Payload) -> SecretString? { newItem(vault: vault, title: "Banque", payload: payload).codeLink }
        let whole: SecretString = "otpauth://totp/ACME:john?secret=JBSWY3DPEHPK3PXP&issuer=ACME&digits=8"
        let own = try readOtp(text: XCTUnwrap(link(.otp(Otp(uri: whole)))))
        XCTAssertEqual([own.issuer, own.account], ["ACME", "john"])
        XCTAssertEqual(own.digits, 8)
        let bare = try readOtp(text: XCTUnwrap(link(.login(Login(username: "ada", otp: "JBSWY3DPEHPK3PXP")))))
        XCTAssertEqual([bare.issuer, bare.account], ["Banque", "ada"])
        XCTAssertEqual(try otpCode(text: bare.uri), try otpCode(text: "JBSWY3DPEHPK3PXP"))
        XCTAssertNil(link(.otp(Otp(uri: "otpauth://hotp/ACME:john?secret=JBSWY3DPEHPK3PXP&issuer=ACME&counter=3"))))
        XCTAssertNil(link(.login(Login(username: "ada", password: "p"))))
        XCTAssertNil(link(.login(Login(username: "ada", otp: "illisible"))))
        XCTAssertNil(link(.secureNote(SecureNote(content: "JBSWY3DPEHPK3PXP"))))
    }

    // MARK: Générateur

    /// Les options rangées par KeyForge 1 se relisent, et donnent les mêmes secrets.
    @MainActor
    func testGeneratorKeepsKeyForge1Options() throws {
        let defaults = try FakeDevice(self).defaults
        defaults.set(Data(#"{"length":64,"uppercase":false,"lowercase":false,"digits":true,"symbols":false,"excludeAmbiguous":false}"#.utf8),
                     forKey: AppSettings.Keys.passwordOptions)
        defaults.set(Data(#"{"wordCount":7,"separator":"_","capitalize":true,"includeNumber":true}"#.utf8),
                     forKey: AppSettings.Keys.passphraseOptions)
        defaults.set(Data(#"{"length":4}"#.utf8), forKey: AppSettings.Keys.pinOptions)
        defaults.set(Data(#"{"length":30,"unicode":false}"#.utf8), forKey: AppSettings.Keys.gibberishOptions)
        let model = GeneratorModel(settings: AppSettings(defaults: defaults))
        XCTAssertEqual(model.secret.value.value.count, 64)
        XCTAssertTrue(model.secret.value.value.allSatisfy { $0.isASCII && $0.isNumber })

        model.mode = .passphrase
        let words = model.secret.value.value.split(separator: "_")
        XCTAssertEqual(words.count, 7)
        XCTAssertTrue(words.allSatisfy { $0.first?.isUppercase == true })
        XCTAssertEqual(words.filter { $0.last?.isNumber == true }.count, 1)
        model.mode = .pin
        XCTAssertEqual(model.secret.value.value.count, 4)
        model.mode = .gibberish
        XCTAssertEqual(model.secret.value.value.count, 30)
        XCTAssertTrue(model.secret.value.value.allSatisfy(\.isASCII))
        XCTAssertEqual(model.history.map(\.mode), [.pin, .passphrase, .password])
        model.clearHistory()
        XCTAssertTrue(model.history.isEmpty)
        // Régler une option ne remplit pas l'historique.
        model.gibberish.length = 40
        XCTAssertEqual(model.secret.value.value.count, 40)
        XCTAssertTrue(model.history.isEmpty)
    }

    /// Les neuf modes se choisissent pour l'ouverture, et l'effet se voit tout de suite.
    @MainActor
    func testDefaultMode() throws {
        let defaults = try FakeDevice(self).defaults
        let settings = AppSettings(defaults: defaults)
        let model = GeneratorModel(settings: settings)
        XCTAssertEqual(model.mode, .password)
        for mode in secretModes().map(\.mode) {
            model.setDefaultMode(mode)
            XCTAssertEqual(model.mode, mode)
            XCTAssertEqual(model.secret.mode, mode)
            XCTAssertEqual(settings.unsaved[.generatorMode], mode.storedName)
            XCTAssertEqual(GeneratorModel(settings: AppSettings(defaults: defaults)).mode, mode)
        }
        // Les noms que KeyForge 1 et les versions d'avant connaissent.
        for mode in GeneratorMode.allCases { XCTAssertEqual(SecretMode(storedName: mode.rawValue), mode.secretMode) }
        XCTAssertEqual(Set(SecretMode.allCases.map(\.storedName)).count, SecretMode.allCases.count)
    }

    /// Un mode venu du coffre vaut au lancement suivant ; un mode inconnu ne change rien, et y reste.
    @MainActor
    func testDefaultModeFromTheVault() throws {
        let settings = AppSettings(defaults: try FakeDevice(self).defaults)
        let model = GeneratorModel(settings: settings)
        XCTAssertEqual(settings.reconcile([.generatorMode: "uuid"]), [:])
        XCTAssertEqual(settings.defaultMode, .uuid)
        XCTAssertEqual(model.mode, .password)
        XCTAssertEqual(settings.reconcile([.generatorMode: "futur"]), [:])
        XCTAssertEqual(settings.defaultMode, .uuid)
        XCTAssertEqual(settings.unsaved, [:])
    }

    // MARK: Confidentialité

    /// Couper « Secrets masqués » ne passe pas outre « S'authentifier pour révéler ».
    func testSecretsShownAtOnce() {
        var policy = privacyLevels()[0].policy
        for (masks, asks, shows) in [(true, false, false), (true, true, false), (false, true, false), (false, false, true)] {
            (policy.maskSecrets, policy.authToReveal) = (masks, asks)
            XCTAssertEqual(policy.showsSecretsAtOnce, shows)
        }
    }

    func testRangesAndDefaults() {
        XCTAssertEqual(PasswordOptions.lengthRange, 4...128)
        XCTAssertEqual(PassphraseOptions.wordRange, 3...20)
        XCTAssertEqual(PinOptions.lengthRange, 4...12)
        XCTAssertEqual(GibberishOptions.lengthRange, 8...128)
        XCTAssertEqual(GibberishOptions().length, 24)
        for separator in PassphraseSeparator.allCases {
            let options = PassphraseOptions(wordCount: 4, separator: separator)
            let phrase = try? forgeSecret(recipe: options.recipe).value.value
            XCTAssertEqual(phrase?.components(separatedBy: separator.rawValue).count, 4)
        }
    }

    func testLabels() {
        XCTAssertEqual([0, 30, 60, 90, 120, 3600, 14_400].map(durationLabel), ["Aussitôt", "30 s", "1 min", "90 s", "2 min", "1 h", "4 h"])
        XCTAssertEqual(counted(1, "entrée", "entrées"), "1 entrée")
        XCTAssertEqual(counted(0, "entrée", "entrées"), "0 entrée")
        XCTAssertEqual(counted(3, "entrée", "entrées"), "3 entrées")
    }

    // MARK: Transfert

    func testLoginsToExport() throws {
        let keeper = try FakeDevice(self).launch()
        try keeper.open(.create, with: .none)
        try keeper.add("Banque", password: "S3cr3t", site: "banque.fr/connexion")
        let gone = try keeper.add("Jetée")
        try keeper.use(.entries) { session in
            _ = try session.trash(ids: [gone])
            let vault = try session.firstVault()
            for (title, payload) in [
                ("Code seul", Payload.login(Login(otp: "JBSWY3DPEHPK3PXP"))),
                ("Note", .secureNote(SecureNote(content: "x"))),
                ("Local", .login(Login(password: "y", urls: ["", "http://nas.local:8080/"]))),
            ] {
                _ = try session.saveItem(item: newItem(vault: vault, title: title, payload: payload))
            }
        }
        let logins = try keeper.use(.none) { try $0.loginsToExport() }
        XCTAssertEqual(logins.map(\.title), ["Banque", "Local"])
        XCTAssertEqual(logins.map(\.password), ["S3cr3t", "y"])
        XCTAssertEqual(logins.map { $0.site?.absoluteString }, ["https://banque.fr/connexion", "http://nas.local:8080/"])
        XCTAssertEqual(logins[0].username, "ada")
    }

    /// Une entrée reprise du remplissage automatique peut être créée aujourd'hui et modifiée avant : on ne le
    /// dit nulle part, export compris.
    func testAModificationBeforeTheCreationIsNotTold() throws {
        let device = try FakeDevice(self)
        var keeper = device.launch()
        try keeper.open(.create, with: .none)
        try keeper.add("Banque")
        _ = keeper.settle()
        keeper.close()
        try device.reinstall()
        keeper = device.launch()
        try keeper.open(.create, with: .none)
        _ = keeper.settle()
        let copy = try XCTUnwrap(keeper.leftCopy(except: []))
        let id = try XCTUnwrap(keeper.importCopy(copy.id, into: nil, with: .none).created.first)
        let item = try keeper.use(.none) { try $0.item(id: id) }
        XCTAssertLessThan(item.updatedAt, item.createdAt)
        XCTAssertNil(item.modifiedAt)
        let login = try XCTUnwrap(keeper.use(.none) { try $0.loginsToExport() }.first)
        XCTAssertEqual(login.updatedAt, login.createdAt)
        // Modifiée depuis, elle le dit de nouveau.
        try keeper.use(.entries) { session in
            var item = try session.item(id: id)
            item.title = "Ma banque"
            _ = try session.saveItem(item: item)
        }
        let changed = try keeper.use(.none) { try $0.item(id: id) }
        XCTAssertEqual(changed.modifiedAt, changed.updatedAt)
    }

    // MARK: Sauvegarde

    /// Restaurer peut affaiblir la confidentialité : il faut s'authentifier, et l'app suit ensuite.
    @MainActor
    func testRestoringSettingsAsksFirst() async throws {
        let device = try FakeDevice(self)
        let owner = FakeOwner()
        let (store, settings) = device.store(owner)
        await store.refresh()
        _ = await store.proceed(with: .start)
        try await store.add(title: "Banque", payload: .login(Login(password: "x")), isFavorite: true)
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        let file = folder.appendingPathComponent("copie.keyforge")
        var relaxed = settings.policy
        relaxed.clipboardClear = 60
        try await store.setPolicy(relaxed)
        let request = BackupRequest(scope: .complete, cost: .minimum)
        let report = try await store.change(.none) {
            try $0.createBackup(file: file, phrase: "une longue phrase", request: request)
        }
        XCTAssertEqual(report.record.items, 1)

        try await store.setPolicy(privacyLevels()[2].policy)
        try await store.prepareToRestore()
        let (backup, changes) = try await store.read { session in
            let backup = try session.openBackup(file: file, phrase: "une longue phrase", limit: nil)
            return (backup, try session.previewRestore(backup: backup, strategy: .replace))
        }
        XCTAssertTrue(changes.settings)
        owner.accepts = false
        do {
            _ = try await store.restore(backup, .replace, changesSettings: changes.settings)
            XCTFail("réglages affaiblis sans authentification")
        } catch { XCTAssertEqual(error as? VaultStoreError, .authenticationRefused) }
        XCTAssertEqual(settings.policy, privacyLevels()[2].policy)

        owner.accepts = true
        let restored = try await store.restore(backup, .replace, changesSettings: changes.settings)
        XCTAssertTrue(restored.verified)
        XCTAssertEqual(settings.policy, relaxed)
        let items = try await store.items(ItemQuery(filter: ItemFilter(state: .active, favorites: true), sort: .title))
        XCTAssertEqual(items.map(\.title), ["Banque"])
    }
}
