import XCTest
@testable import KeyForge

/// Développeur, Récupération et générateur : ce que leurs écrans font du cœur, contre le vrai.
final class ToolLogicTests: XCTestCase {
    @MainActor
    private func started() async throws -> (VaultStore, AppSettings, FakeDevice) {
        let device = try FakeDevice(self)
        let (store, settings) = device.store()
        let isOpen = await store.proceed(with: .start)
        XCTAssertTrue(isOpen)
        return (store, settings, device)
    }

    private func file(_ name: String, _ text: String = "") throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        let file = folder.appendingPathComponent(name)
        if !text.isEmpty { try Data(text.utf8).write(to: file) }
        return file
    }

    // MARK: Coupures

    func testNothingIsLostWhenALongValueWraps() {
        let cut = "\u{200B}"
        XCTAssertEqual("ada@ex.fr".withBreakableKeys, "ada@ex.fr".breakable)
        let key = String(repeating: "aZ9+", count: 10)
        XCTAssertEqual("Ma clé\u{A0}:\n\(key) fin".withBreakableKeys, "Ma clé\u{A0}:\n\(key.breakable) fin")
        for text in ["", " ", "a\n\nb ", "Aujourd'hui, l'eau est froide.", "\(key)\n\(key)\n", "🥦 \(key)"] {
            XCTAssertEqual(text.withBreakableKeys.replacingOccurrences(of: cut, with: ""), text)
        }
        XCTAssertEqual("Aujourd'hui, l'eau est froide.".withBreakableKeys, "Aujourd'hui, l'eau est froide.")
        // Dans une phrase, une adresse seulement.
        XCTAssertEqual("Compte\u{A0}: ada@ex.fr. Merci".withBreakableAddresses, "Compte\u{A0}: \("ada@ex.fr.".breakable) Merci")
        XCTAssertEqual("Pour banque.example".withBreakableKeys, "Pour \("banque.example".breakable)")
        for text in ["Boulangerie", "Fin. Puis 3.14159", "Anniversaire.", ""] {
            XCTAssertEqual(text.withBreakableAddresses, text)
        }
        XCTAssertTrue("cheval-Bleu.nuage_72".looksLikeWords)
        for secret in ["", "16xW-.6k5wA:9YNEjeAk", "motdepasse", "anticonstitutionnellement-et-vite"] {
            XCTAssertFalse(secret.looksLikeWords, secret)
        }
    }

    // MARK: Générateur

    @MainActor
    func testEveryModeAndProfile() throws {
        let defaults = try FakeDevice(self).defaults
        let settings = AppSettings(defaults: defaults)
        let model = GeneratorModel(settings: settings)
        XCTAssertEqual(Set(secretModes().map(\.mode)), Set(SecretMode.allCases))
        for info in secretModes() {
            model.apply(info.recipe)
            XCTAssertEqual(model.mode, info.mode)
            XCTAssertEqual(model.secret.mode, info.mode)
            XCTAssertNil(model.problem)
            XCTAssertTrue(model.matches(info.recipe), info.title)
            XCTAssertFalse(info.mode.symbol.isEmpty)
        }
        XCTAssertEqual(model.history.count, 9)
        for profile in secretProfiles() {
            let before = model.secret.value
            model.apply(profile.recipe)
            XCTAssertTrue(model.matches(profile.recipe), profile.title)
            XCTAssertNotEqual(model.secret.value, before)
            XCTAssertEqual(model.history.first?.value, before)
        }
        // Les réglages se retrouvent au lancement suivant ; ceux que KeyForge 1 ignore ne voyagent pas.
        model.apply(.token(TokenRecipe(encoding: .base32, bytes: 16)))
        model.apply(.recoveryCodes(RecoveryCodesRecipe(alphabet: .digits, count: 4, groups: 3, groupLength: 4)))
        let again = GeneratorModel(settings: AppSettings(defaults: defaults))
        XCTAssertEqual(again.token, TokenOptions(encoding: .base32, bytes: 16))
        XCTAssertEqual(again.recoveryCodes, RecoveryCodesOptions(alphabet: .digits, count: 4, groups: 3, groupLength: 4))
        XCTAssertFalse(settings.unsaved.keys.contains(.generatorMode))
        XCTAssertTrue(GeneratorMode.allCases.allSatisfy { mode in
            secretModes().contains { $0.mode == mode.secretMode && $0.title == mode.title }
        })
    }

    /// Un modèle refusé ne fait pas passer l'ancien secret pour le sien.
    @MainActor
    func testRefusedTemplate() throws {
        let model = GeneratorModel(settings: AppSettings(defaults: try FakeDevice(self).defaults))
        model.mode = .template
        model.template.isWritten = true
        model.template.written = "AAA-999"
        XCTAssertNil(model.problem)
        XCTAssertEqual(model.secret.value.value.count, 7)
        let kept = model.secret
        model.template.written = "abc"
        XCTAssertNotNil(model.problem)
        XCTAssertEqual(model.secret, kept)
        model.template.written = "A{8}"
        XCTAssertNil(model.problem)
        XCTAssertEqual(model.secret.value.value.count, 8)
        // La légende dit vrai : chaque caractère annoncé est lu par le cœur.
        for (symbol, _) in TemplateOptions.legend where symbol.count == 1 && symbol != "\\" {
            XCTAssertNoThrow(try forgeSecret(recipe: TemplateOptions(pattern: symbol).recipe), symbol)
        }
        XCTAssertNoThrow(try forgeSecret(recipe: TemplateOptions(pattern: "\\Q-A{3}").recipe))
        XCTAssertThrowsError(try forgeSecret(recipe: ApiKeyOptions(prefix: "clé ").recipe))
    }

    /// Chaque mode a au moins un curseur, et le bouger change le secret.
    @MainActor
    func testEveryModeHasItsSlider() throws {
        let model = GeneratorModel(settings: AppSettings(defaults: try FakeDevice(self).defaults))
        func text(_ mode: SecretMode, _ change: () -> Void) -> String {
            model.mode = mode
            change()
            XCTAssertNil(model.problem)
            XCTAssertEqual(model.secret.mode, mode)
            return model.secret.value.value
        }
        for mode in secretModes().map(\.mode) {
            switch mode {
            case .password: XCTAssertEqual(text(mode) { model.password.length = 33 }.count, 33)
            case .passphrase: XCTAssertEqual(text(mode) { model.passphrase.wordCount = 9 }.split(separator: "-").count, 9)
            case .pin: XCTAssertEqual(text(mode) { model.pin.length = 11 }.count, 11)
            case .gibberish: XCTAssertEqual(text(mode) { model.gibberish.length = 70 }.count, 70)
            case .apiKey: XCTAssertEqual(text(mode) { model.apiKey.length = 50 }.count, 4 + 50)
            case .token:
                model.token.encoding = .hex
                XCTAssertEqual(text(mode) { model.token.bytes = 48 }.count, 96)
            case .recoveryCodes:
                XCTAssertEqual(text(mode) { model.recoveryCodes.count = 7 }.split(separator: "\n").count, 7)
            case .uuid: XCTAssertEqual(text(mode) { model.uuid.count = 3 }.split(separator: "\n").count, 3)
            case .template: XCTAssertEqual(text(mode) { model.template.groups.count = 6 }.split(separator: "-").count, 6)
            }
        }
    }

    /// Un modèle régulier se règle aux curseurs ; un autre reste écrit, au caractère près.
    func testTemplateGroups() throws {
        XCTAssertEqual(TemplateOptions().recipe, secretModes().first { $0.mode == .template }?.recipe)
        for draw in TemplateDraw.allCases {
            for separator in PassphraseSeparator.allCases {
                for (count, length) in [(1, 1), (1, 24), (2, 3), (8, 1), (8, 24)] {
                    let groups = TemplateGroups(count: count, length: length, draw: draw, separator: separator)
                    let secret = try forgeSecret(recipe: TemplateOptions(groups: groups).recipe)
                    XCTAssertEqual(secret.value.value.count, count * (length + 1) - 1)
                    let read = try XCTUnwrap(TemplateGroups(pattern: groups.pattern), groups.pattern)
                    XCTAssertEqual(read.pattern, groups.pattern)
                    // Un seul groupe ne dit rien de son séparateur.
                    if count > 1 { XCTAssertEqual(read, groups) }
                }
            }
        }
        let irregular = [
            "", "-", "abc", "XX-XXX", "XX-XX.XX", "XX--XX", "XX-", "-XX", "XX-xx", "A{8}", "\\X", "XX:XX",
            String(repeating: "X", count: 25), Array(repeating: "X", count: 9).joined(separator: "-"),
        ]
        for pattern in irregular {
            XCTAssertNil(TemplateGroups(pattern: pattern), pattern)
            let options = TemplateOptions(pattern: pattern)
            XCTAssertTrue(options.isWritten)
            XCTAssertEqual(options.pattern, pattern)
        }
        // Écrire part des groupes affichés ; revenir aux curseurs garde ce qui a été écrit.
        var options = TemplateOptions(pattern: "99-99")
        options.isWritten = true
        XCTAssertEqual(options.pattern, "99-99")
        options.isWritten = false
        options.groups.count = 3
        options.isWritten = true
        XCTAssertEqual(options.pattern, "99-99-99")
        options.isWritten = false
        options.groups.count = 2
        options.isWritten = true
        options.written = "AAA-999"
        options.isWritten = false
        XCTAssertEqual(options.pattern, "99-99")
        options.isWritten = true
        XCTAssertEqual(options.pattern, "AAA-999")
    }

    /// Les réglages rangés par le build d'avant se relisent ; ceux d'aujourd'hui aussi.
    func testFormerOptionsAreKept() throws {
        func read<T: Decodable>(_ json: String) throws -> T { try JSONDecoder().decode(T.self, from: Data(json.utf8)) }
        XCTAssertEqual(try read(#"{"version":"v7"}"#), UuidOptions(version: .v7))
        XCTAssertEqual(
            try read(#"{"pattern":"9999 9999","excludeAmbiguous":false}"#),
            TemplateOptions(
                groups: TemplateGroups(count: 2, length: 4, draw: .digit, separator: .space), excludeAmbiguous: false)
        )
        let written: TemplateOptions = try read(#"{"pattern":"AAA-999-xxxx","excludeAmbiguous":true}"#)
        XCTAssertEqual(written, TemplateOptions(written: "AAA-999-xxxx", isWritten: true))
        let uuid = UuidOptions(version: .v7, count: 5, uppercase: true, hyphens: false)
        XCTAssertEqual(try JSONDecoder().decode(UuidOptions.self, from: JSONEncoder().encode(uuid)), uuid)
        var kept = written
        kept.isWritten = false
        for options in [written, kept, TemplateOptions()] {
            XCTAssertEqual(try JSONDecoder().decode(TemplateOptions.self, from: JSONEncoder().encode(options)), options)
        }
    }

    @MainActor
    func testForgedSecretsAreStoredAsWhatTheyAre() async throws {
        let (store, _, _) = try await started()
        let codes = try forgeSecret(recipe: RecoveryCodesOptions().recipe)
        XCTAssertFalse(codes.isForLogin)
        let id = try await store.add(title: "Secours", payload: try codes.payload(name: "", service: " Banque "))
        guard case .recovery(let stored) = try await store.item(id).payload else { return XCTFail("codes") }
        XCTAssertEqual(stored.service, "Banque")
        XCTAssertEqual(stored.codes.map(\.code.value), codes.value.value.split(separator: "\n").map(String.init))
        let token = try forgeSecret(recipe: TokenOptions().recipe)
        XCTAssertEqual(
            try token.payload(name: " API_TOKEN ", service: ""),
            .apiSecret(ApiSecret(name: "API_TOKEN", value: token.value))
        )
        let password = try forgeSecret(recipe: PasswordOptions().recipe)
        XCTAssertTrue(password.isForLogin)
    }

    /// Un profil par mode se garde, se retrouve au lancement suivant et se rejoue ; rien n'en part de l'appareil.
    @MainActor
    func testOwnProfiles() throws {
        let defaults = try FakeDevice(self).defaults
        let settings = AppSettings(defaults: defaults), model = GeneratorModel(settings: settings)
        XCTAssertEqual(model.profiles, [])
        var recipes: [SecretRecipe] = []
        for info in secretModes() {
            model.apply(info.recipe)
            if info.mode == .password { model.password.length = 41 }
            if info.mode == .template { model.template = TemplateOptions(written: "AAA-9{4}", isWritten: true) }
            model.saveProfile(named: info.mode == .pin ? "  " : " Mon \(info.mode) ")
            let recipe = try XCTUnwrap(model.profiles.last?.recipe, info.title)
            XCTAssertTrue(model.matches(recipe), info.title)
            XCTAssertEqual(recipe.mode, info.mode)
            XCTAssertTrue(recipe.summary.hasSuffix("."), recipe.summary)
            XCTAssertFalse(model.profiles.contains { $0.options.contains(model.secret.value.value) }, "aucun secret tiré n'est gardé")
            recipes.append(recipe)
        }
        XCTAssertEqual(model.profiles.first { $0.secretMode == .pin }?.name, "Code PIN", "sans nom, celui du mode")
        XCTAssertEqual(model.profiles.first?.name, "Mon password")

        let again = GeneratorModel(settings: AppSettings(defaults: defaults))
        XCTAssertEqual(again.profiles, model.profiles)
        XCTAssertEqual(again.profiles.compactMap(\.recipe), recipes)
        for recipe in recipes {
            again.apply(recipe)
            XCTAssertNil(again.problem)
            XCTAssertTrue(again.matches(recipe))
        }

        let id = try XCTUnwrap(again.profiles.first?.id)
        again.renameProfile(id, to: " Banque ")
        again.renameProfile(id, to: " ")
        again.apply(.pin(PinRecipe(length: 9)))
        again.updateProfile(id)
        XCTAssertEqual(again.profiles.first?.name, "Banque")
        XCTAssertEqual(again.profiles.first?.id, id)
        XCTAssertEqual(again.profiles.first?.recipe, .pin(PinRecipe(length: 9)))
        again.deleteProfile(id)
        XCTAssertEqual(GeneratorModel(settings: AppSettings(defaults: defaults)).profiles.count, recipes.count - 1)
        XCTAssertFalse(settings.unsaved.values.contains { $0.contains("Banque") || $0.contains("Mon ") })
    }

    /// Une option apparue depuis prend sa valeur d'origine ; un profil illisible n'emporte pas les autres, et
    /// reste rangé.
    @MainActor
    func testProfilesOfAnotherVersion() throws {
        let settings = AppSettings(defaults: try FakeDevice(self).defaults)
        func stored(_ mode: String, _ options: String) throws -> GeneratorProfile {
            let json = ["id": UUID().uuidString, "name": mode, "mode": mode, "options": options]
            return try JSONDecoder().decode(GeneratorProfile.self, from: JSONEncoder().encode(json))
        }
        let older = try stored("password", #"{"length":30,"symbols":false}"#)
        XCTAssertEqual(older.recipe, PasswordOptions(length: 30, symbols: false).recipe)
        let nested = try stored("template", #"{"groups":{"count":2,"draw":"9"},"excludeAmbiguous":false,"inconnu":[1]}"#)
        XCTAssertEqual(
            nested.recipe, TemplateOptions(groups: TemplateGroups(count: 2, draw: .digit), excludeAmbiguous: false).recipe
        )
        let unknown = try stored("futur", "{}"), broken = try stored("pin", "abîmé")
        let strange = try stored("token", #"{"encoding":"base99"}"#)
        for profile in [unknown, broken, strange] { XCTAssertNil(profile.recipe) }

        settings.store([unknown, older, broken], key: "generator.profiles")
        let model = GeneratorModel(settings: settings)
        XCTAssertEqual(model.profiles.compactMap(\.recipe).count, 1)
        model.saveProfile(named: "Neuf")
        XCTAssertEqual(GeneratorModel(settings: settings).profiles.map(\.name), ["futur", "password", "pin", "Neuf"])
    }

    // MARK: Développeur

    @MainActor
    func testDeveloper() async throws {
        let (store, _, _) = try await started()
        let vault = try XCTUnwrap(store.vaults.first?.id)
        var overview = try await store.read { try $0.developerOverview() }
        XCTAssertEqual(overview, DeveloperOverview(projects: [], due: []))

        let project = try await store.change(.shared) { try $0.createProject(name: "Boutique") }
        let text = try Dotenv.parse(text: "API_KEY=un\nVIDE=\nfaux\nPORT=80\nPORT=81\n")
        XCTAssertEqual(text.issues().map(\.label), [
            "Ligne 3\u{A0}: pas de signe égal", "Ligne 5\u{A0}: «\u{A0}PORT\u{A0}» déjà défini ligne 4\u{A0}: la dernière valeur compte",
        ])
        let changes = try await store.change {
            try $0.importDotenv(project: project, environment: "test", vault: vault, file: text)
        }
        XCTAssertEqual(changes.summary, "2 secrets ajoutés")
        XCTAssertEqual(changes.skipped.map(\.label), ["VIDE\u{A0}: valeur vide"])
        let again = try await store.read {
            try $0.previewDotenv(project: project, environment: "test", vault: vault, file: text)
        }
        XCTAssertTrue(again.isEmpty)
        XCTAssertEqual(again.summary, "Rien à changer")

        var summary = try await store.read { try $0.project(project) }
        XCTAssertEqual(summary.contents, "3 environnements · 2 secrets")
        XCTAssertEqual(summary.firstComparison?.left, "développement")
        XCTAssertEqual(summary.firstComparison?.right, "test")

        let secrets = try await store.read { try $0.environmentSecrets(project: project, environment: "test") }
        let id = try XCTUnwrap(secrets.first { $0.name == "API_KEY" }?.item.id)
        var secret = try await store.read { try $0.developerSecret(id) }
        XCTAssertEqual(secret.secret.value, "un")
        XCTAssertEqual(secret.rotation, .unscheduled)
        XCTAssertEqual(secret.projectName, "Boutique")

        // Loin de l'échéance, puis proche.
        try await store.change { _ = try $0.setRotation(id: id, everyDays: 90) }
        secret = try await store.read { try $0.developerSecret(id) }
        guard case .upToDate = secret.rotation else { return XCTFail("à jour") }
        XCTAssertFalse(secret.rotation.isPressing)
        try await store.change { _ = try $0.setRotation(id: id, everyDays: 10) }
        secret = try await store.read { try $0.developerSecret(id) }
        XCTAssertTrue(secret.rotation.isPressing)
        overview = try await store.read { try $0.developerOverview() }
        XCTAssertEqual(overview.due.map(\.item), [id])
        XCTAssertEqual(overview.place(of: overview.due[0]), "Boutique · test")
        XCTAssertEqual(overview.due[0].rotation, secret.rotation)

        for format in ForgedValueFormat.allCases {
            let before = secret.secret.value
            var forge = ForgedValue()
            forge.draw(format)
            XCTAssertTrue(forge.isReady)
            let value = forge.value
            try await store.change { _ = try $0.renewSecret(id: id, value: value, expiresAt: nil) }
            secret = try await store.read { try $0.developerSecret(id) }
            XCTAssertNotEqual(secret.secret.value, before)
            XCTAssertTrue(secret.secret.value.value.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || "-_".contains($0)) })
        }
        let versions = try await store.revisions(of: id)
        XCTAssertGreaterThanOrEqual(versions.count, ForgedValueFormat.allCases.count)

        try await store.trash([id])
        do {
            _ = try await store.read { try $0.developerSecret(id) }
            XCTFail("à la corbeille")
        } catch { XCTAssertEqual((error as? KeyForgeError)?.code, .notFound) }
        try await store.change(.entries) { _ = try $0.deleteProject(id: project) }
        do {
            summary = try await store.read { try $0.project(project) }
            XCTFail("effacé")
        } catch { XCTAssertEqual((error as? KeyForgeError)?.code, .notFound) }
    }

    /// L'ordre des environnements, et une clé d'API qui change de projet sans changer de valeur.
    @MainActor
    func testEnvironmentOrderAndAttachedSecrets() async throws {
        let (store, _, _) = try await started()
        let (shop, blog) = try await store.change(.shared) {
            (try $0.createProject(name: "Boutique"), try $0.createProject(name: "Blog"))
        }
        func names() async throws -> [String] {
            try await store.read { try $0.project(shop).environments.map(\.name) }
        }
        let order = Array(try await names().reversed())
        try await store.change(.shared) { try $0.reorderEnvironments(project: shop, order: order) }
        var found = try await names()
        XCTAssertEqual(found, order)
        // Une liste périmée est refusée, et ne supprime rien.
        do {
            try await store.change(.shared) { try $0.reorderEnvironments(project: shop, order: Array(order.dropLast())) }
            XCTFail("liste incomplète")
        } catch { XCTAssertEqual((error as? KeyForgeError)?.code, .invalid) }
        found = try await names()
        XCTAssertEqual(found, order)

        let key = try await store.add(title: "Clé", payload: .apiSecret(ApiSecret(name: "API_KEY", value: "valeur")))
        let test = SecretPlace(project: shop, environment: "test"), other = SecretPlace(project: blog, environment: "production")
        func attachable(_ place: SecretPlace) async throws -> [AttachableSecret] {
            try await store.read { try $0.attachableSecrets(to: place) }
        }
        var choices = try await attachable(test)
        XCTAssertEqual(choices.map(\.id), [key])
        XCTAssertNil(choices[0].place)
        try await store.change { try $0.attach(key, to: test) }
        choices = try await attachable(test)
        XCTAssertEqual(choices, [])
        choices = try await attachable(other)
        XCTAssertEqual(choices.map(\.place), ["Boutique · test"])
        try await store.change { try $0.attach(key, to: other) }
        var secret = try await store.read { try $0.developerSecret(key) }
        XCTAssertEqual([secret.projectName, secret.secret.environment, secret.secret.value.value], ["Blog", "production", "valeur"])
        // Le nom est pris là-bas : refusée, elle reste où elle est.
        try await store.change {
            _ = try $0.addSecret(project: shop, secret: NewSecret(vault: $0.firstVault(), environment: "test", name: "API_KEY", value: "autre"))
        }
        do {
            try await store.change { try $0.attach(key, to: test) }
            XCTFail("nom déjà pris")
        } catch {}
        try await store.change { try $0.attach(key, to: nil) }
        secret = try await store.read { try $0.developerSecret(key) }
        XCTAssertNil(secret.projectName)
        XCTAssertEqual(secret.secret.value, "valeur")
        let versions = try await store.revisions(of: key)
        XCTAssertEqual(versions, [], "aucun contenu n'a été remplacé")
    }

    /// Ajouter, remplacer et copier un document : l'étape se lit, et l'arrêt ne laisse rien.
    @MainActor
    func testDocumentsAreTrackedAndStopped() async throws {
        let (store, _, _) = try await started(), home = try XCTUnwrap(store.vaults.first?.id)
        let source = try file("film.bin")
        try Data(repeating: 7, count: 40_000_000).write(to: source)
        let operation = LongOperation()
        func halted(_ work: @escaping @MainActor (OperationTracker) async throws -> Void) async -> OperationHalt? {
            do {
                try await operation.run { trackers in
                    // Demandé avant le premier bloc : l'arrêt est sûr, quelle que soit la vitesse du banc.
                    operation.stop()
                    try await work(trackers[0])
                }
                XCTFail("allée à son terme")
                return nil
            } catch { return OperationHalt(error) }
        }
        let new = NewDocument(vault: home, mime: "video/mp4", title: "Film")
        var halt = await halted { tracker in try await store.change { _ = try $0.addDocument(file: source, document: new, tracker: tracker) } }
        XCTAssertEqual(halt, .stopped)
        var titles = try await store.read { try $0.titles() }
        XCTAssertEqual(titles, [])

        var steps: Set<OperationStep> = []
        let id = try await operation.run { trackers in
            let watch = Task { while !Task.isCancelled { steps.insert(trackers[0].progress().step); try? await Task.sleep(for: .milliseconds(1)) } }
            defer { watch.cancel() }
            return try await store.change { try $0.addDocument(file: source, document: new, tracker: trackers[0]) }
        }
        XCTAssertTrue(steps.isSubset(of: [.waiting, .installing, .finished]), "\(steps)")
        titles = try await store.read { try $0.titles() }
        XCTAssertEqual(titles, ["Film"])

        let other = try file("autre.bin")
        try Data(repeating: 9, count: 3_000_000).write(to: other)
        halt = await halted { tracker in
            try await store.change { _ = try $0.replaceDocument(id: id, file: other, fileName: "autre.bin", mime: "video/mp4", tracker: tracker) }
        }
        XCTAssertEqual(halt, .stopped)
        let presence = ScreenPresence()
        halt = await halted { tracker in _ = try await store.writeCopy(for: presence) { try $0.exportDocument(id: id, tracker: tracker) } }
        XCTAssertEqual(halt, .stopped)
        let copy = try await store.writeCopy(for: presence) { try $0.exportDocument(id: id) }
        XCTAssertEqual(try Data(contentsOf: XCTUnwrap(copy)).count, 40_000_000, "le document n'a pas été remplacé")
        for subject in [OperationSubject.backup, .document, .leaks] {
            XCTAssertFalse(OperationStep.allCases.contains { $0.label(for: subject).isEmpty })
        }
    }

    func testRotationChoices() {
        XCTAssertEqual(RotationPeriod.choices(current: nil), [nil, 30, 60, 90, 180, 365])
        XCTAssertEqual(RotationPeriod.choices(current: 45), [nil, 30, 45, 60, 90, 180, 365])
        XCTAssertEqual([nil, 1, 90, 365].map(RotationPeriod.label), ["Jamais", "Chaque jour", "Tous les 90 jours", "Tous les ans"])
    }

    /// Sans rythme, l'échéance de la valeur rappelle encore ; la retirer ne touche ni la valeur ni le rythme.
    @MainActor
    func testExpiryOutlivesTheRhythm() async throws {
        XCTAssertEqual(RotationPeriod.confirmation(nil, expiresAt: nil), "Plus de rappel")
        XCTAssertEqual(RotationPeriod.confirmation(nil, expiresAt: Date()), "Rythme enregistré")
        XCTAssertEqual(RotationPeriod.confirmation(30, expiresAt: nil), "Rythme enregistré")
        let (store, _, _) = try await started()
        let id = try await store.add(title: "Clé", payload: .apiSecret(ApiSecret(name: "API_KEY", value: "avant")))
        let expiry = Date().addingTimeInterval(5 * 86_400)
        try await store.change {
            _ = try $0.renewSecret(id: id, value: "après", expiresAt: expiry)
            _ = try $0.setRotation(id: id, everyDays: nil)
        }
        var secret = try await store.read { try $0.developerSecret(id) }
        XCTAssertNotNil(secret.expiresAt)
        XCTAssertTrue(secret.rotation.isPressing)
        let later = Date(timeIntervalSince1970: (Date().timeIntervalSince1970 + 60 * 86_400).rounded())
        try await store.change { try $0.setExpiry(later, of: id) }
        secret = try await store.read { try $0.developerSecret(id) }
        XCTAssertEqual(secret.expiresAt, later)
        XCTAssertFalse(secret.rotation.isPressing)
        try await store.change { try $0.setExpiry(nil, of: id) }
        secret = try await store.read { try $0.developerSecret(id) }
        XCTAssertNil(secret.expiresAt)
        XCTAssertEqual(secret.rotation, .unscheduled)
        XCTAssertEqual(secret.secret.value, "après")
    }

    /// Un secret neuf porte son échéance et son rythme ; corriger une échéance passée part de demain.
    @MainActor
    func testNewSecretIsDated() async throws {
        let now = Date()
        XCTAssertGreaterThan(ExpiryChoice.start(from: now.addingTimeInterval(-86_400)), now)
        XCTAssertGreaterThan(ExpiryChoice.start(from: nil), now.addingTimeInterval(80 * 86_400))
        let far = now.addingTimeInterval(400 * 86_400)
        XCTAssertEqual(ExpiryChoice.start(from: far), far)

        let (store, _, _) = try await started()
        let home = try XCTUnwrap(store.vaults.first?.id)
        let expiry = ExpiryChoice.usual
        let id = try await store.change {
            let project = try $0.createProject(name: "Boutique")
            return try $0.addSecret(project: project, secret: NewSecret(
                vault: home, environment: "production", name: "API_KEY", value: "v", expiresAt: expiry, rotateEveryDays: 180
            ))
        }
        let secret = try await store.read { try $0.developerSecret(id) }
        XCTAssertEqual(try XCTUnwrap(secret.expiresAt).timeIntervalSince(expiry), 0, accuracy: 0.01)
        XCTAssertEqual(secret.secret.rotateEveryDays, 180)
        XCTAssertEqual(try XCTUnwrap(secret.rotation.due).timeIntervalSince(expiry), 0, accuracy: 0.01)
    }

    /// La taille et le préfixe tirent une autre valeur ; une saisie n'a plus de réglages, qui l'écraseraient.
    func testForgedValueFollowsItsSettings() {
        var forge = ForgedValue()
        XCTAssertFalse(forge.isReady)
        for format in ForgedValueFormat.allCases {
            forge.draw(format)
            XCTAssertTrue(forge.isDrawn)
            for size in [format.size?.range.lowerBound, format.size?.range.upperBound].compactMap({ $0 }) {
                let before = forge.value
                forge.size = size
                XCTAssertNil(forge.problem)
                XCTAssertNotEqual(forge.value, before)
            }
        }
        forge.draw(.hexToken)
        forge.size = 20
        XCTAssertEqual(forge.value.value.count, 40)
        // Le même format garde sa taille ; un autre reprend la sienne.
        forge.draw(.hexToken)
        XCTAssertEqual(forge.value.value.count, 40)
        forge.draw(.password)
        XCTAssertEqual(forge.value.value.count, 32)

        forge.draw(.apiKey)
        XCTAssertTrue(forge.value.value.hasPrefix("key_"))
        forge.prefix = "kf-Test_1"
        XCTAssertTrue(forge.value.value.hasPrefix("kf-Test_1"))
        XCTAssertEqual(forge.value.value.count, 9 + 40)
        let kept = forge.value
        for refused in ["clé_", "a b", "a#", "\"", "$x", String(repeating: "p", count: 33)] {
            forge.prefix = refused
            XCTAssertNotNil(forge.problem, refused)
            XCTAssertEqual(forge.value, kept)
            XCTAssertFalse(forge.isReady)
        }
        // Un autre format n'a pas de préfixe : il n'est plus en cause.
        forge.draw(.uuid)
        XCTAssertTrue(forge.isReady)
        forge.value = "la mienne"
        XCTAssertFalse(forge.isDrawn)
        XCTAssertTrue(forge.isReady)
        // Le préfixe refusé, dont le champ n'est plus à l'écran, ne bloque pas le tirage suivant.
        forge.draw(.apiKey)
        XCTAssertTrue(forge.isReady)
        XCTAssertTrue(forge.value.value.hasPrefix("key_"))
    }

    /// Une clé sans nom de variable en reçoit un, puis se rattache ; un refus la laisse telle quelle.
    @MainActor
    func testAttachingAKeyThatNeedsAName() async throws {
        for (text, name) in [
            ("Clé Stripe", "CLE_STRIPE"), (" api-key ", "API_KEY"), ("2e clé", "_2E_CLE"), ("déjà_BON", "DEJA_BON"), ("", ""),
        ] {
            XCTAssertEqual(VariableName.suggestion(from: text), name)
            XCTAssertEqual(VariableName.isValid(name), !name.isEmpty)
        }
        for name in ["clé", "A B", "1A", "A-B", ""] { XCTAssertFalse(VariableName.isValid(name), name) }

        let (store, _, _) = try await started()
        let project = try await store.change(.shared) { try $0.createProject(name: "Boutique") }
        let place = SecretPlace(project: project, environment: "test")
        let id = try await store.add(title: "Clé Stripe", payload: .apiSecret(ApiSecret(name: "", value: "valeur")))
        try await store.change {
            _ = try $0.addSecret(project: project, secret: NewSecret(vault: $0.firstVault(), environment: "test", name: "PRIS", value: "x"))
        }
        func refusal(_ name: String?) async -> (any Error)? {
            do {
                try await store.change { try $0.attach(id, to: place, named: name) }
                return nil
            } catch { return error }
        }
        for (name, asked) in [(nil, "CLE_STRIPE"), ("à moi", "à moi"), ("PRIS", nil)] as [(String?, String?)] {
            let error = await refusal(name)
            let proposed = await store.nameToAsk(for: id, typed: name, after: try XCTUnwrap(error))
            XCTAssertEqual(proposed, asked)
            let secret = try await store.read { try $0.developerSecret(id) }
            XCTAssertEqual(secret.secret.name, "")
            XCTAssertNil(secret.projectName)
        }
        let error = await refusal(" CLE_STRIPE ")
        XCTAssertNil(error)
        let secret = try await store.read { try $0.developerSecret(id) }
        XCTAssertEqual([secret.secret.name, secret.projectName, secret.secret.value.value], ["CLE_STRIPE", "Boutique", "valeur"])
    }

    /// Les clés rangées comme entrées, et où vont les passkeys.
    @MainActor
    func testVaultKeysAndPasskeyNotes() async throws {
        let (store, _, _) = try await started()
        let key = SshKey(algorithm: "ssh-ed25519", publicKey: "ssh-ed25519 AAAA", privateKey: "clé", fingerprint: "SHA256:x")
        try await store.add(title: "Banque", payload: .login(Login(username: "ada", password: "x")))
        let kept = try await store.add(title: "Serveur", payload: .sshKey(key))
        let thrown = try await store.add(title: "Ancien", payload: .sshKey(key))
        try await store.trash([thrown])
        let found = try await store.items(.vaultKeys).map(\.id)
        XCTAssertEqual(found, [kept])

        let notes = [SyncStatus.Mode.off, .waiting, .on].map { SyncStatus(mode: $0).passkeyNotes }
        XCTAssertEqual(Set(notes.map(\.first)).count, 3)
        XCTAssertTrue(notes[0][0].contains("cet appareil") && notes[2][0].contains("iCloud"))
        XCTAssertTrue(notes.allSatisfy { $0.count == 2 && $0[1].contains("Apple") })
    }

    // MARK: Récupération

    /// Une phrase tapée sans se voir se tape deux fois ; vue, ou tirée au sort, une seule.
    func testBackupPhraseIsTypedTwice() {
        var typed = NewBackupPhrase()
        XCTAssertTrue(typed.asksAgain, "les deux champs sont là dès le départ")
        XCTAssertFalse(typed.isReady)
        typed.phrase = "une longue phrase"
        XCTAssertFalse(typed.isReady || typed.differs)
        typed.again = "une longue phrqse"
        XCTAssertTrue(typed.differs)
        XCTAssertFalse(typed.isReady)
        typed.again = typed.phrase
        XCTAssertTrue(typed.isReady && !typed.differs)

        // Vue, elle suffit ; cachée de nouveau, elle se retape.
        (typed.isShown, typed.again) = (true, "")
        XCTAssertTrue(typed.isReady && !typed.asksAgain)
        typed.isShown = false
        XCTAssertFalse(typed.isReady)
        (typed.phrase, typed.again) = ("courte", "courte")
        XCTAssertFalse(typed.isLongEnough || typed.isReady)

        // Tirée au sort, puis cachée : personne ne l'a tapée. Retouchée, si.
        typed.forge()
        XCTAssertTrue(typed.isShown && typed.isReady && typed.again.isEmpty)
        XCTAssertNotNil(typed.forgedStrength)
        typed.isShown = false
        XCTAssertTrue(typed.isReady && !typed.asksAgain)
        typed.phrase.value += "x"
        XCTAssertNil(typed.forgedStrength)
        XCTAssertFalse(typed.isReady)
    }

    /// Masquée par le délai, sans qu'on l'ait demandé, une phrase vue ne se retape pas ; retouchée, si.
    func testBackupPhraseMaskedByTheDelay() {
        var typed = NewBackupPhrase()
        (typed.isShown, typed.phrase) = (true, "une longue phrase")
        typed.willMask()
        typed.isShown = false
        XCTAssertTrue(typed.isReady && !typed.asksAgain)
        typed.phrase.value += "x"
        XCTAssertTrue(typed.asksAgain, "la fin s'est tapée sans se voir")
        XCTAssertFalse(typed.isReady)
        typed.again = typed.phrase
        XCTAssertTrue(typed.isReady)

        // Tapée masquée, puis montrée : ce qui compte est qu'elle ait été vue.
        typed = NewBackupPhrase()
        typed.phrase = "une longue phrase"
        typed.willMask()
        XCTAssertTrue(typed.asksAgain, "jamais montrée, elle n'a pas été vue")
        typed.isShown = true
        typed.willMask()
        typed.isShown = false
        XCTAssertTrue(typed.isReady && !typed.asksAgain)
    }

    @MainActor
    func testChosenBackupAndVerification() async throws {
        let (store, _, _) = try await started()
        let id = try await store.add(title: "Banque", payload: .login(Login(username: "ada", password: "x")))
        try await store.add(title: "Forum", payload: .login(Login(username: "ada", password: "y")))
        try await store.change(.shared) { try $0.setPreference(preference: .haptics, value: "false") }
        let inventory = try await store.read { try $0.backupInventory() }
        XCTAssertEqual(inventory.items.map(\.title), ["Banque", "Forum"])
        XCTAssertEqual(inventory.vaults.count, 1)

        var plan = BackupPlan(extent: .chosen)
        XCTAssertFalse(plan.hasContent)
        XCTAssertEqual(plan.selection.summary, "Rien n'est choisi")
        plan.selection.items = [id]
        plan.selection.settings = true
        XCTAssertTrue(plan.hasContent)
        XCTAssertEqual(plan.selection.summary, "1 entrée et les réglages")
        let copy = try file("choisie.keyforge"), phrase: SecretString = "une longue phrase pour la sauvegarde"
        let request = plan.request(withoutDamagedFiles: false)
        let report = try await store.change(.none) { try $0.createBackup(file: copy, phrase: phrase, request: request) }
        XCTAssertEqual(report.record.items, 1)
        func need() async throws -> BackupStanding.Need { try await store.read { try $0.backupStanding() }.need }
        var state = try await need()
        XCTAssertEqual(state, .missing, "une partie ne protège pas le reste")

        let info = try inspectBackup(file: copy)
        XCTAssertFalse(info.isCostly)
        let found = try await store.change(.none) {
            try $0.verifyBackup(file: copy, phrase: phrase, limit: nil)
        }
        XCTAssertTrue(found.known)
        XCTAssertTrue(found.preview.lines.contains { $0.label == "1 entrée" })
        XCTAssertTrue(found.preview.lines.contains { $0.label == "Les réglages" })

        for extent in [BackupPlan.Extent.complete, .archive] {
            let whole = try file("entière.keyforge"), request = BackupPlan(extent: extent).request(withoutDamagedFiles: false)
            try await store.change(.none) { _ = try $0.createBackup(file: whole, phrase: phrase, request: request) }
            state = try await need()
            XCTAssertEqual(state, .unverified)
            try await store.change(.none) { _ = try $0.verifyBackup(file: whole, phrase: phrase, limit: nil) }
            state = try await need()
            XCTAssertEqual(state, .none)
        }
        let records = try await store.read { try $0.backups() }
        XCTAssertEqual(records.map(\.mode.label), ["Archive", "Sauvegarde complète", "Sauvegarde choisie"])
    }

    /// Un projet choisi amène ses secrets, corbeille et archives comprises : la liste le dit, et le fichier les a.
    @MainActor
    func testProjectBackupBringsItsSecrets() async throws {
        let (store, _, _) = try await started()
        let home = try XCTUnwrap(store.vaults.first?.id)
        let (project, ids) = try await store.change { session in
            let project = try session.createProject(name: "Boutique")
            let ids = try ["ACTIVE", "ARCHIVED", "TRASHED"].map {
                try session.addSecret(project: project, secret: NewSecret(vault: home, environment: "production", name: $0, value: "v"))
            }
            return (project, ids)
        }
        try await store.setArchived([ids[1]], true)
        try await store.trash([ids[2]])
        let alone = try await store.add(title: "Seule", payload: .apiSecret(ApiSecret(name: "ALONE", value: "v")))
        let inventory = try await store.read { try $0.backupInventory() }
        XCTAssertEqual(inventory.projectOf, Dictionary(uniqueKeysWithValues: ids.map { ($0, project) }))
        func reasons(_ selection: BackupSelection) -> [UUID: String] {
            inventory.items.reduce(into: [:]) { $0[$1.id] = inventory.reason(for: $1, in: selection) }
        }
        XCTAssertEqual(reasons(BackupSelection(items: [alone])), [:])
        XCTAssertEqual(reasons(BackupSelection(projects: [project])), Dictionary(uniqueKeysWithValues: ids.map { ($0, "Déjà avec son projet") }))
        XCTAssertEqual(reasons(BackupSelection(vaults: [home], projects: [project]))[ids[0]], "Déjà avec son coffre")

        let plan = BackupPlan(extent: .chosen, selection: BackupSelection(projects: [project]))
        XCTAssertTrue(plan.hasContent)
        let copy = try file("projet.keyforge"), request = plan.request(withoutDamagedFiles: false)
        let report = try await store.change(.none) {
            try $0.createBackup(file: copy, phrase: "une longue phrase pour la sauvegarde", request: request)
        }
        XCTAssertEqual(report.record.items, 3)
    }

    /// Relire une sauvegarde de KeyForge 1 ne change rien au coffre : le journal note la vérification, comme
    /// pour toute autre, et elle seule.
    @MainActor
    func testOldBackupIsReadWithoutRestoring() async throws {
        let (store, _, _) = try await started()
        let old = try file("ancienne.txt")
        try Vectors.data("backup-v4.txt").write(to: old)
        let secrets = try JSONDecoder().decode([String: String].self, from: Vectors.data("secrets.json"))
        let phrase = SecretString(try XCTUnwrap(secrets["phrase"]))
        let format = try inspectBackup(file: old).format
        XCTAssertEqual(format, .keyForge1)
        try await store.add(title: "Banque", payload: .login(Login(password: "x")))
        let before = try await store.read { (try $0.backupInventory(), try $0.journalPage(JournalChoice()).entries) }
        let found = try await store.change(.none) { try $0.verifyBackup(file: old, phrase: phrase, limit: nil) }
        XCTAssertGreaterThan(found.preview.items, 0)
        XCTAssertFalse(found.known)
        let after = try await store.read { (try $0.backupInventory(), try $0.journalPage(JournalChoice()).entries) }
        XCTAssertEqual(after.0, before.0)
        XCTAssertEqual(after.1.count, before.1.count + 1)
        XCTAssertEqual(after.1.first?.kind, .backupVerified)
        let backups = try await store.read { try $0.backups() }
        XCTAssertEqual(backups, [])
    }

    @MainActor
    func testDamagedFiles() async throws {
        let (store, _, device) = try await started()
        let vault = try XCTUnwrap(store.vaults.first?.id)
        let source = try file("contrat.txt", "contenu")
        let id = try await store.change {
            try $0.addDocument(file: source, document: NewDocument(vault: vault, mime: "text/plain", title: "Contrat"))
        }
        var damaged = try await store.read { try $0.damagedEntries() }
        XCTAssertEqual(damaged, [])
        let blobs = device.folder.url.appendingPathComponent("blobs")
        for name in try FileManager.default.contentsOfDirectory(atPath: blobs.path) {
            try FileManager.default.removeItem(at: blobs.appendingPathComponent(name))
        }
        damaged = try await store.read { try $0.damagedEntries() }
        XCTAssertEqual(damaged.map(\.isMissing), [true])
        XCTAssertEqual(damaged.first?.items.map(\.id), [id])
        // La sauvegarde le refuse, puis le nomme si l'on s'en passe.
        let copy = try file("sans.keyforge")
        let refused = BackupPlan().request(withoutDamagedFiles: false), accepted = BackupPlan().request(withoutDamagedFiles: true)
        do {
            _ = try await store.change(.none) { try $0.createBackup(file: copy, phrase: "une longue phrase sûre", request: refused) }
            XCTFail("endommagé")
        } catch { XCTAssertEqual((error as? KeyForgeError)?.code, .damaged) }
        let report = try await store.change(.none) { try $0.createBackup(file: copy, phrase: "une longue phrase sûre", request: accepted) }
        XCTAssertEqual(report.omitted.count, 1)
    }

    @MainActor
    func testImportAndPlainExport() async throws {
        let (store, _, _) = try await started()
        let vault = try XCTUnwrap(store.vaults.first?.id)
        let unknown = try file("x.csv", "alpha;beta;gamma\nForum;ada;s3cret\nForum;ada;s3cret\n")
        do {
            _ = try await store.read { try $0.readImport(file: unknown, options: ImportOptions()) }
            XCTFail("colonnes inconnues")
        } catch { XCTAssertEqual((error as? KeyForgeError)?.code, .unsupported) }
        var columns = try readCsvColumns(file: unknown)
        XCTAssertEqual(columns.name(1, hasHeader: true), "beta")
        XCTAssertEqual(columns.name(1, hasHeader: false), "Colonne 2")
        columns.suggested.hasHeader = true
        for field in CsvField.allCases { columns.suggested[keyPath: field.column] = nil }
        XCTAssertFalse(columns.suggested.isUsable)
        columns.suggested.assign(0, to: .title)
        columns.suggested.assign(1, to: .password)
        columns.suggested.assign(1, to: .username)
        XCTAssertNil(columns.suggested.password, "une colonne ne sert qu'une fois")
        columns.suggested.assign(2, to: .password)
        XCTAssertTrue(columns.suggested.isUsable)
        let map = columns.suggested
        let pending = try await store.read { try $0.readImport(file: unknown, options: ImportOptions(columns: map)) }
        let preview = try await store.read { try $0.previewImport(pending: pending, vault: vault) }
        XCTAssertEqual(preview.count(keepingDuplicates: false), 1)
        XCTAssertEqual(preview.count(keepingDuplicates: true), 2)
        let outcome = try await store.change { try $0.importItems(pending: pending, vault: vault) }
        XCTAssertEqual(outcome.summary, "1 entrée importée, 1 doublon écarté")

        for format in [PlaintextFormat.csv, .json] {
            let export = try await store.change(.none) {
                try $0.exportPlaintext(format: format, filter: ItemFilter(state: .active))
            }
            XCTAssertEqual(export.count, 1)
            XCTAssertEqual(export.remarks, [])
            XCTAssertTrue(try String(contentsOf: export.path, encoding: .utf8).contains("s3cret"))
            try await store.read { try $0.clearExports() }
            XCTAssertFalse(FileManager.default.fileExists(atPath: export.path.path))
        }
        let empty = PlaintextExport(path: unknown, count: 3, flattened: [UUID()], formulaLike: [UUID(), UUID()], documents: [UUID()])
        XCTAssertEqual(empty.remarks.count, 3)
    }

    // MARK: Opérations longues

    /// Un coffre qui a un gros document : chaque lecture dure assez pour être arrêtée en route.
    @MainActor
    private func heavy() async throws -> VaultStore {
        let (store, _, _) = try await started()
        let source = try file("film.bin")
        try Data(count: 64 << 20).write(to: source)
        let home = try XCTUnwrap(store.vaults.first?.id)
        try await store.change {
            _ = try $0.addDocument(file: source, document: NewDocument(vault: home, mime: "video/mp4", title: "Film"))
        }
        try await store.add(title: "Banque", payload: .login(Login(username: "ada", password: "secret")))
        return store
    }

    private let quick = BackupRequest(scope: .complete, cost: .minimum)

    /// Attend cette étape de l'une des opérations, puis l'arrête et fait `body`. L'écran, lui, ne regarde que
    /// quelques fois par seconde. Hors du fil principal, et le suivi arrêté d'ici : occupé un instant, le fil
    /// principal laisserait passer l'étape.
    private nonisolated func at(
        _ step: OperationStep, _ trackers: [OperationTracker], _ body: @escaping @MainActor @Sendable () -> Void
    ) -> Task<Void, Never> {
        Task.detached(priority: .high) {
            for _ in 0..<10_000 where !Task.isCancelled {
                if trackers.contains(where: { $0.progress().step == step }) {
                    let stopping = Task { @MainActor in body() }
                    trackers.forEach { $0.cancel() }
                    return await stopping.value
                }
                try? await Task.sleep(for: .milliseconds(1))
            }
            if !Task.isCancelled { XCTFail("jamais arrivée à l'étape \(step)") }
        }
    }

    /// L'avancement vient du cœur, étape par étape, et ne dépasse jamais la fin.
    @MainActor
    func testProgressIsReal() async throws {
        let store = try await heavy(), target = try file("copie.keyforge"), request = quick
        let operation = LongOperation()
        var seen: [LongOperation.Progress] = []
        let watch = Task { @MainActor in
            while !Task.isCancelled {
                if seen.last != operation.progress { seen.append(operation.progress) }
                try? await Task.sleep(for: .milliseconds(5))
            }
        }
        _ = try await operation.run { trackers in
            try await store.change(.none) {
                try $0.createBackup(file: target, phrase: "une longue phrase", request: request, tracker: trackers[0])
            }
        }
        watch.cancel()
        XCTAssertFalse(operation.isRunning || operation.isStopped)
        XCTAssertTrue(seen.contains { ($0.percent ?? 0) > 0 && ($0.percent ?? 100) < 100 }, "\(seen)")
        XCTAssertTrue(seen.allSatisfy { (0...100).contains($0.percent ?? 0) })
        XCTAssertFalse(OperationStep.allCases.contains { $0.label.isEmpty })
    }

    /// Arrêtée, chaque opération échoue avec `cancelled`, sans rien laisser ni rien changer.
    @MainActor
    func testStoppingLeavesNothing() async throws {
        let store = try await heavy(), request = quick, phrase: SecretString = "une longue phrase"
        let target = try file("copie.keyforge"), folder = target.deletingLastPathComponent()
        let operation = LongOperation()

        /// Lance `work`, l'arrête à cette étape, et rend ce que l'écran en dira.
        func stopped<T>(at step: OperationStep, _ work: @MainActor ([OperationTracker]) async throws -> T) async -> OperationHalt? {
            do {
                _ = try await operation.run(calls: 2) { trackers in
                    let stop = at(step, trackers) { operation.stop() }
                    defer { stop.cancel() }
                    return try await work(trackers)
                }
                XCTFail("allée à son terme : \(step)")
                return nil
            } catch {
                XCTAssertTrue(operation.isStopped && !operation.isRunning)
                return OperationHalt(error)
            }
        }

        var halt = await stopped(at: .writing) { trackers in
            try await store.change(.none) {
                try $0.createBackup(file: target, phrase: phrase, request: request, tracker: trackers[0])
            }
        }
        XCTAssertEqual(halt, .stopped)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: folder.path), [], "aucun fichier partiel")
        halt = await stopped(at: .checking) { trackers in try await store.read { try $0.damagedEntries(tracker: trackers[0]) } }
        XCTAssertEqual(halt, .stopped)

        _ = try await store.change(.none) { try $0.createBackup(file: target, phrase: phrase, request: request) }
        halt = await stopped(at: .reading) { trackers in
            try await store.change(.none) {
                try $0.verifyBackup(file: target, phrase: phrase, limit: nil, tracker: trackers[0]).known
            }
        }
        XCTAssertEqual(halt, .stopped)
        halt = await stopped(at: .reading) { trackers in
            try await store.read {
                let opened = try $0.openBackup(file: target, phrase: phrase, limit: nil, tracker: trackers[0])
                return try $0.previewRestore(backup: opened, strategy: .merge, tracker: trackers[1]).settings
            }
        }
        XCTAssertEqual(halt, .stopped)
        // Rien ne reste en travers : la même opération refaite aboutit.
        let isKnown = try await operation.run { trackers in
            try await store.change(.none) {
                try $0.verifyBackup(file: target, phrase: phrase, limit: nil, tracker: trackers[0]).known
            }
        }
        XCTAssertTrue(isKnown && !operation.isStopped)
        // Hors de toute opération, le bouton ne fait rien.
        operation.stop()
        XCTAssertFalse(operation.isStopped)
    }

    /// Une restauration arrêtée avant d'être écrite ne change rien ; arrêtée pendant sa relecture, elle est
    /// faite, et l'écran ne prétend ni qu'elle a échoué, ni qu'elle est vérifiée.
    @MainActor
    func testStoppingARestoreIsToldHonestly() async throws {
        let store = try await heavy(), request = quick, phrase: SecretString = "une longue phrase"
        let target = try file("copie.keyforge")
        _ = try await store.change(.none) { try $0.createBackup(file: target, phrase: phrase, request: request) }

        // Un appareil neuf, où tout est à ranger.
        let (other, _, _) = try await started()
        let backup = try await other.read { try $0.openBackup(file: target, phrase: phrase, limit: nil) }
        let operation = LongOperation()
        do {
            _ = try await operation.run { trackers in
                let stop = at(.installing, trackers) { operation.stop() }
                defer { stop.cancel() }
                return try await other.restore(backup, .merge, changesSettings: false, tracker: trackers[0])
            }
            XCTFail("restaurée malgré l'arrêt")
        } catch { XCTAssertEqual(OperationHalt(error), .stopped) }
        XCTAssertEqual(other.vaults.map(\.active).reduce(0, +), 0, "rien n'a changé")

        let report = try await operation.run { trackers in
            let stop = at(.verifying, trackers) { operation.stop() }
            defer { stop.cancel() }
            return try await other.restore(backup, .merge, changesSettings: false, tracker: trackers[0])
        }
        XCTAssertFalse(report.verified)
        XCTAssertTrue(operation.isStopped)
        XCTAssertEqual(other.vaults.map(\.active).reduce(0, +), 2, "la restauration est entière")
        let damaged = try await other.read { try $0.damagedEntries() }
        XCTAssertEqual(damaged, [])
        let told = report.conclusion(isInterrupted: true)
        XCTAssertFalse(told.isSure)
        XCTAssertTrue(told.text.contains("est faite") && told.text.contains("arrêtée"))
        XCTAssertFalse(report.conclusion(isInterrupted: false).isSure)
        var whole = report
        whole.verified = true
        XCTAssertTrue(whole.conclusion(isInterrupted: true).isSure)
        XCTAssertNil(other.unseenRestore)
    }

    @MainActor
    func testMessagesLeftOutOfABackup() async throws {
        let (store, _, _) = try await started()
        let target = try file("copie.keyforge"), request = quick
        var report = try await store.change(.none) {
            try $0.createBackup(file: target, phrase: "une longue phrase", request: request)
        }
        XCTAssertNil(report.waitingNote)
        report.waitingMessages = 1
        XCTAssertEqual(report.waitingNote?.contains("1 message reçu attend d'être rangé"), true)
        report.waitingMessages = 3
        XCTAssertEqual(report.waitingNote?.contains("3 messages reçus attendent d'être rangés"), true)
    }

    /// « Permet d'y revenir » ne se dit que d'une sauvegarde qui a tout.
    @MainActor
    func testOnlyAWholeBackupIsCalledSafe() async throws {
        let (store, _, _) = try await started()
        try await store.add(title: "Banque", payload: .login(Login(username: "ada", password: "secret")))
        for (scope, isWhole) in [(BackupScope.archive, true), (.complete, false), (.selective(BackupSelection(settings: true)), false)] {
            let target = try file("copie-\(scope).keyforge")
            var report = try await store.change(.none) {
                try $0.createBackup(
                    file: target, phrase: "une longue phrase", request: BackupRequest(scope: scope, cost: .minimum)
                )
            }
            XCTAssertEqual(report.holdsEverything, isWhole, "\(scope)")
            report.waitingMessages = 1
            XCTAssertFalse(report.holdsEverything)
            (report.waitingMessages, report.omitted) = (0, [DamagedFile(file: UUID(), items: [], missing: true)])
            XCTAssertFalse(report.holdsEverything)
        }
    }

    /// Une sauvegarde d'abord : proposée dès que « Remplacer » ferait disparaître quelque chose.
    @MainActor
    func testReplacingWarnsWhenSomethingWouldBeLost() async throws {
        let (store, _, _) = try await started()
        let target = try file("copie.keyforge"), request = quick
        _ = try await store.change(.none) { try $0.createBackup(file: target, phrase: "une longue phrase", request: request) }
        func changes(_ strategy: RestoreStrategy) async throws -> RestoreChanges {
            try await store.read {
                try $0.previewRestore(backup: $0.openBackup(file: target, phrase: "une longue phrase", limit: nil), strategy: strategy)
            }
        }
        try await store.add(title: "Banque", payload: .login(Login(username: "ada", password: "secret")))
        let replacing = try await changes(.replace), merging = try await changes(.merge)
        XCTAssertTrue(replacing.losesContent)
        XCTAssertFalse(merging.losesContent)
    }

    /// « Remplacer » nomme les entrées qu'il effacerait, et compte le reste.
    @MainActor
    func testReplacingNamesWhatItRemoves() async throws {
        let (store, _, _) = try await started()
        try await store.add(title: "Gardée", payload: .login(Login(username: "ada", password: "secret")))
        let target = try file("copie.keyforge"), request = quick
        _ = try await store.change(.none) { try $0.createBackup(file: target, phrase: "une longue phrase", request: request) }
        try await store.add(title: "Neuve", payload: .login(Login(username: "ada", password: "secret")))
        let thrown = try await store.add(title: "Jetée", payload: .login(Login(username: "ada", password: "secret")))
        try await store.trash([thrown])
        try await store.createVault(VaultDetails(name: "Travail", icon: "briefcase.fill", color: "violet"))
        func outlook(_ strategy: RestoreStrategy) async throws -> RestoreOutlook {
            try await store.read {
                try $0.restoreOutlook(of: $0.openBackup(file: target, phrase: "une longue phrase", limit: nil), strategy)
            }
        }
        let replacing = try await outlook(.replace)
        XCTAssertEqual(replacing.deletedItems.map(\.title), ["Jetée", "Neuve"])
        XCTAssertEqual(replacing.changes.otherDeletions.map(\.label), ["1 coffre"])
        for strategy in [RestoreStrategy.merge, .copies] {
            let other = try await outlook(strategy)
            XCTAssertEqual(other.deletedItems, [])
            XCTAssertEqual(other.changes.otherDeletions.map(\.label), [])
        }
    }

    /// Ce qui ne reviendra pas se dit ; ce qui est déjà en place, non.
    func testSkippedRecordsAreTold() {
        func changes(_ reasons: [RecordSkipReason]) -> RestoreChanges {
            RestoreChanges(
                summary: RestoreSummary(created: 0, replaced: 0, deleted: 0, unchanged: 0, skipped: 0, conflicts: 0),
                deleted: [], skipped: reasons.map { SkippedRecord(kind: .item, id: UUID(), reason: $0) },
                conflicts: [], missing: [], settings: false
            )
        }
        XCTAssertEqual(changes([.identical, .alreadyPresent, .existingKept]).lostRecords, [])
        let lost = changes([.missingVault, .missingVault, .missingItem, .missingIdentity]).lostRecords
        XCTAssertEqual(lost.count, 3)
        XCTAssertTrue(lost[0].hasPrefix("2 éléments") && lost[1].hasPrefix("1 version") && lost[2].hasPrefix("1 clé"), "\(lost)")
    }
}
