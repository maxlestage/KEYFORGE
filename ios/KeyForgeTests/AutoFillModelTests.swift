import Foundation
import XCTest
@testable import KeyForge

/// Les demandes d'iOS, jusqu'à la réponse rendue.
@MainActor
final class AutoFillModelTests: XCTestCase {
    private let bank = AutofillPlace(sites: ["banque.fr"])
    private var answers: [AutofillAnswer] = []

    private func model(_ fake: FakeExtension) -> AutoFillModel {
        answers = []
        let model = AutoFillModel(desk: fake.desk())
        model.onAnswer = { [weak self] in self?.answers.append($0) }
        return model
    }

    private func settled(_ model: AutoFillModel, file: StaticString = #filePath, line: UInt = #line) async {
        await eventually("la demande aboutit", file: file, line: line) {
            model.phase != .locked && model.phase != .unlocking
        }
    }

    func testSingleEntry() async throws {
        let (device, id) = try deviceWithBank()
        let fake = FakeExtension(device)
        var model = model(fake)
        model.start(.single(id.uuidString, bank))
        await settled(model)
        XCTAssertEqual(answers, [.password(AutofillCredential(user: "ada", password: "hunter2"))])
        XCTAssertEqual(fake.requests.count, 1)
        // Une seule réponse.
        model.cancel()
        await model.unlock()
        XCTAssertEqual(answers.count, 1)

        // Disparue, ou devenue celle d'un autre site : la liste.
        for request in [
            AutoFillModel.Request.single(UUID().uuidString, bank), .single(nil, bank),
            .single(id.uuidString, AutofillPlace(sites: ["mal.fr"])),
        ] {
            model = self.model(fake)
            model.start(request)
            await settled(model)
            XCTAssertEqual(model.phase, .ready)
            XCTAssertEqual(answers, [])
        }
        XCTAssertEqual(model.list.others.map(\.id), [id])
    }

    /// Un mot de passe ne part vers un autre site qu'après l'avertissement.
    func testElsewhereMustBeConfirmed() async throws {
        let (device, id) = try deviceWithBank()
        let model = model(FakeExtension(device))
        model.start(.list(AutofillPlace(sites: ["https://mal.fr/banque"]), nil))
        await settled(model)
        let entry = try XCTUnwrap(model.list.others.first)
        XCTAssertEqual(entry.id, id)
        await model.choose(entry)
        XCTAssertEqual(answers, [])
        XCTAssertEqual(model.chosenElsewhere, entry)
        let warning = model.warning(for: entry)
        XCTAssertTrue(warning.contains("banque.fr") && warning.contains("mal.fr"), warning)
        await model.giveElsewhere(entry)
        XCTAssertEqual(answers.count, 1)
        XCTAssertEqual(model.phase, .answered)
        XCTAssertEqual(model.list, AutofillList(suggested: [], others: []), "rien ne reste en mémoire")
    }

    /// Sans site d'un côté ou de l'autre, rien n'affirme que l'entrée est au mauvais endroit.
    func testWarningClaimsOnlyWhatIsKnown() async throws {
        let (device, _) = try deviceWithBank()
        let fake = FakeExtension(device)
        for (place, isElsewhere) in [
            (AutofillPlace(sites: ["mal.fr"]), true), (AutofillPlace(app: "Banque+"), false), (AutofillPlace(), false),
        ] {
            let model = model(fake)
            model.start(.list(place, nil))
            await settled(model)
            let entry = try XCTUnwrap(model.list.others.first)
            await model.choose(entry)
            XCTAssertEqual(model.chosenElsewhere, entry, "la confirmation reste")
            XCTAssertEqual(model.warningTitle, isElsewhere ? "Ce n'est pas le site de cette entrée" : "Vérifiez la destination")
            let warning = model.warning(for: entry)
            XCTAssertEqual(warning.contains("imite"), isElsewhere, warning)
            if let app = place.app { XCTAssertTrue(warning.contains("banque.fr") && warning.contains(app), warning) }
            // Une entrée sans site n'est pas celle d'un autre.
            var bare = entry
            bare.site = nil
            model.chosenElsewhere = bare
            XCTAssertEqual(model.warningTitle, "Vérifiez la destination")
            XCTAssertEqual(answers, [])
        }
    }

    // MARK: Insérer

    /// Forger ne demande rien ; prendre dans le coffre demande le propriétaire, puis un choix averti.
    func testInsertFromVault() async throws {
        let (device, id) = try deviceWithBank()
        let keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        let token = try keeper.use(.entries) { session in
            // Un code sans mot de passe ni nom d'utilisateur.
            let login = Login(otp: "otpauth://hotp/Jeton?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0")
            let item = newItem(vault: try session.vaults()[0].id, title: "Agence", payload: .login(login))
            _ = try session.saveItem(item: item)
            return item.id
        }
        _ = keeper.settle()
        keeper.close()

        let fake = FakeExtension(device)
        let expected: [(UUID, VaultText, SecretString)] = [
            (id, .username, "ada"), (id, .password, "hunter2"), (token, .code, "755224"),
        ]
        for (item, text, value) in expected {
            let model = model(fake), asked = fake.requests.count
            model.start(.insertText)
            XCTAssertEqual(model.phase, .ready)
            XCTAssertEqual(fake.requests.count, asked, "le générateur n'ouvre rien")
            model.start(.insertFromVault)
            await eventually("le coffre s'ouvre") { model.phase == .ready && !model.list.others.isEmpty }
            XCTAssertEqual(fake.requests.count, asked + 1)
            XCTAssertEqual(model.list.suggested, [])
            XCTAssertEqual(model.list.others.map(\.id), [token, id])
            let entry = try XCTUnwrap(model.list.others.first { $0.id == item })
            XCTAssertEqual(model.texts(of: entry), item == id ? [.username, .password] : [.code])
            await model.choose(entry)
            XCTAssertEqual(answers, [], "rien avant l'accord")
            XCTAssertEqual(model.chosenElsewhere, entry)
            XCTAssertEqual(model.warningTitle, "Vérifiez la destination")
            await model.insert(text, of: entry)
            XCTAssertEqual(answers, [.text(value)])
            XCTAssertEqual(model.list, AutofillList(suggested: [], others: []), "rien ne reste en mémoire")
        }
        XCTAssertEqual(try device.autofill.depositIDs().count, 1, "le compteur avance avant que le code ne sorte")
    }

    /// Revenu au générateur, ou l'écran parti : le coffre se referme, et se redemande.
    func testInsertFromVaultCloses() async throws {
        let (device, _) = try deviceWithBank()
        let fake = FakeExtension(device), model = model(fake)
        func openVault() async throws -> AutofillEntry {
            model.start(.insertFromVault)
            await eventually("le coffre s'ouvre") { model.phase == .ready && !model.list.others.isEmpty }
            return try XCTUnwrap(model.list.others.first)
        }
        for leaves in [false, true] {
            let entry = try await openVault()
            if leaves { model.close() } else { model.backToForge() }
            XCTAssertEqual(model.phase, leaves ? .locked : .ready)
            XCTAssertEqual(model.request, leaves ? .insertFromVault : .insertText)
            XCTAssertEqual(model.list, AutofillList(suggested: [], others: []))
            XCTAssertEqual(model.texts(of: entry), [.username])
            for text in VaultText.allCases { await model.insert(text, of: entry) }
            XCTAssertEqual(answers, [])
        }
        XCTAssertEqual(fake.requests.count, 2)

        // Refusé : rien ne s'ouvre, et le générateur reste là.
        fake.accepts = false
        model.start(.insertFromVault)
        await eventually("refusé") { model.phase == .locked && fake.requests.count == 3 }
        XCTAssertEqual(model.list.others, [])
        model.backToForge()
        XCTAssertEqual(model.phase, .ready)
        model.insert("forgé")
        XCTAssertEqual(answers, [.text("forgé")])
    }

    /// L'écran se couvre dès qu'il a quelque chose à cacher, et l'app quittée ferme le coffre.
    func testCover() async throws {
        let (device, _) = try deviceWithBank()
        let model = model(FakeExtension(device))
        model.start(.list(bank, nil))
        XCTAssertFalse(model.isCovered(isCaptured: true), "verrouillé, il ne montre rien")
        await settled(model)
        XCTAssertFalse(model.isCovered(isCaptured: false))
        XCTAssertTrue(model.isCovered(isCaptured: true))
        model.hostBecame(.inactive)
        XCTAssertTrue(model.isCovered(isCaptured: false))
        model.hostBecame(.active)
        XCTAssertFalse(model.isCovered(isCaptured: false))
        XCTAssertFalse(model.list.suggested.isEmpty, "un instant de côté ne ferme rien")
        model.hostBecame(.inactive)
        model.hostBecame(.background)
        XCTAssertEqual(model.phase, .locked)
        XCTAssertEqual(model.list, AutofillList(suggested: [], others: []))
        model.hostBecame(.active)

        // Le secret forgé reste couvert jusqu'au retour.
        model.start(.insertText)
        model.hostBecame(.background)
        XCTAssertEqual(model.phase, .ready)
        XCTAssertTrue(model.isCovered(isCaptured: false))
        model.hostBecame(.active)
        XCTAssertFalse(model.isCovered(isCaptured: false))
        XCTAssertEqual(answers, [])
    }

    func testForgeOptionsAreKept() throws {
        let suite = "KeyForgeTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        var options = ForgeOptions.load(from: defaults)
        XCTAssertEqual(options, ForgeOptions())
        options.mode = .pin
        options.pin.length = 8
        options.password.symbols = false
        options.store(in: defaults)
        XCTAssertEqual(ForgeOptions.load(from: defaults), options)
        XCTAssertEqual(options.recipe, options.pin.recipe)
        XCTAssertEqual(try forgeSecret(recipe: options.recipe).value.value.count, 8)
        // Illisibles : ceux du départ, sans bloquer l'écran.
        defaults.set(Data("?".utf8), forKey: "forge.options")
        XCTAssertEqual(ForgeOptions.load(from: defaults), ForgeOptions())
    }

    // MARK: Choisir

    func testSearch() async throws {
        let (device, id) = try deviceWithBank()
        let model = model(FakeExtension(device))
        model.start(.list(bank, nil))
        await settled(model)
        XCTAssertEqual(model.list.suggested.map(\.id), [id])
        model.search = "introuvable"
        await model.refresh()
        XCTAssertEqual(model.list.suggested, [])
        model.search = "BANQ"
        await model.refresh()
        await model.choose(try XCTUnwrap(model.list.suggested.first))
        XCTAssertEqual(answers.count, 1)
    }

    func testRefusedAuthentication() async throws {
        let (device, _) = try deviceWithBank()
        let fake = FakeExtension(device)
        fake.accepts = false
        let model = model(fake)
        model.start(.list(bank, nil))
        await eventually("refusé") { model.phase == .locked && fake.requests.count == 1 }
        XCTAssertEqual(model.list.suggested, [])
        fake.accepts = true
        await model.unlock()
        XCTAssertEqual(model.phase, .ready)
        model.cancel()
        XCTAssertEqual(answers, [.cancelled])
    }

    func testPasskeys() async throws {
        let (device, _) = try deviceWithBank()
        let fake = FakeExtension(device)
        var model = model(fake)
        let creation = PasskeyCreation(
            request: PasskeyRequest(relyingParty: "banque.fr", username: "ada", userHandle: Data([1]), algorithms: [-7]),
            clientDataHash: Data(repeating: 2, count: 32), requiresVerification: true
        )
        model.start(.create(creation))
        // Verrouillé, cet écran-là dit le compte : enregistré, il se couvre déjà.
        XCTAssertTrue(model.isCovered(isCaptured: true))
        XCTAssertFalse(model.isCovered(isCaptured: false))
        await settled(model)
        guard case .created(let passkey, creation)? = answers.first else { return XCTFail("\(model.phase)") }
        XCTAssertEqual(try device.autofill.depositIDs().count, 1)
        let kinds = try XCTUnwrap(fake.published.last).map(\.kind)
        XCTAssertTrue(kinds.contains(.passkey(credentialId: passkey.credentialId, userHandle: SecretBytes(Data([1])))))

        // Dans la liste d'un site qui l'accepte.
        let demand = PasskeyDemand(relyingParty: "banque.fr", clientDataHash: Data(repeating: 3, count: 32))
        model = self.model(fake)
        model.start(.list(bank, demand))
        await settled(model)
        XCTAssertEqual(model.passkeys.map(\.credentialId), [passkey.credentialId])
        XCTAssertEqual(model.list.suggested.count, 1)
        model.search = "rien"
        XCTAssertEqual(model.visiblePasskeys, [])
        await model.choose(model.passkeys[0])
        guard case .signedIn(let answer, demand)? = answers.first else { return XCTFail("\(model.phase)") }
        XCTAssertEqual(answer.credentialId, passkey.credentialId)

        // Déjà choisie dans la feuille d'iOS.
        model = self.model(fake)
        model.start(.signIn(passkey.credentialId, demand))
        await settled(model)
        guard case .signedIn? = answers.first else { return XCTFail("\(model.phase)") }
        model = self.model(fake)
        model.start(.signIn(Data([1, 2]), demand))
        await settled(model)
        guard case .failed = model.phase else { return XCTFail("\(model.phase)") }
        model.cancel()
        XCTAssertEqual(answers, [.passkeyGone])

        // Le site la connaît déjà.
        var known = creation
        known.request.excluded = [passkey.credentialId]
        model = self.model(fake)
        model.start(.create(known))
        await settled(model)
        XCTAssertEqual(answers, [.alreadyKnown])
        XCTAssertEqual(try device.autofill.depositIDs().count, 1)
    }

    /// La passkey n'a pas pu être rangée : le site n'en sait rien.
    func testUnkeptPasskeyIsNotGiven() async throws {
        let (device, _) = try deviceWithBank()
        let model = model(FakeExtension(device))
        device.exchange.ignoresWrites = true
        model.start(.create(PasskeyCreation(
            request: PasskeyRequest(relyingParty: "banque.fr", username: "ada", userHandle: Data([1]), algorithms: []),
            clientDataHash: Data(repeating: 2, count: 32)
        )))
        await settled(model)
        guard case .failed = model.phase else { return XCTFail("\(model.phase)") }
        XCTAssertEqual(answers, [])
    }

    func testSave() async throws {
        let (device, id) = try deviceWithBank()
        let fake = FakeExtension(device)
        var model = model(fake)
        let request = SaveRequest(service: "banque.fr", username: "ada", password: "nouveau")
        model.start(.save(request, bank))
        await settled(model)
        guard case .update(let entry) = model.savePlan else { return XCTFail("\(model.savePlan)") }
        XCTAssertEqual(entry.id, id)
        XCTAssertEqual(try device.autofill.depositIDs(), [], "rien avant l'accord")
        await model.confirmSave()
        await model.confirmSave()
        XCTAssertEqual(answers, [.saved])
        XCTAssertEqual(try device.autofill.depositIDs().count, 1)
        XCTAssertEqual(fake.published.count, 1)

        model = self.model(fake)
        model.start(.save(request, bank))
        await settled(model)
        XCTAssertEqual(answers, [.saved])
        XCTAssertEqual(try device.autofill.depositIDs().count, 1)
    }

    /// Rien n'est prêt : l'écran dit d'ouvrir l'app, et rien n'est rendu.
    func testNeverOpened() async throws {
        let model = model(FakeExtension(try FakeDevice(self)))
        model.start(.list(bank, nil))
        await settled(model)
        guard case .failed(let title, let message) = model.phase else { return XCTFail("\(model.phase)") }
        XCTAssertEqual(title, "Ouvrez KeyForge")
        XCTAssertTrue(message.contains("Ouvrez l'app KeyForge"))
        XCTAssertEqual(answers, [])
    }

    func testConfiguration() async throws {
        let (locked, _) = try deviceWithBank()
        for (device, asks) in [(locked, 1), (try deviceWithBank(protected: false).0, 0)] {
            let fake = FakeExtension(device), model = model(fake)
            model.start(.configuration)
            await settled(model)
            XCTAssertEqual(model.phase, .ready)
            XCTAssertEqual(fake.requests.count, asks)
            XCTAssertEqual(fake.published.map { $0.map(\.service) }, [["banque.fr"]])
            model.finishConfiguration()
            XCTAssertEqual(answers, [.configured])
        }
        // KeyForge 1 : les suggestions portent déjà les identifiants que gardera le nouveau coffre.
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-50.sealed.txt")
        let fake = FakeExtension(device), model = model(fake)
        model.start(.configuration)
        await settled(model)
        let known = Set(try Vectors.expected("vault-50").map(\.id))
        let items = try XCTUnwrap(fake.published.last).map(\.item)
        XCTAssertFalse(items.isEmpty)
        XCTAssertTrue(items.allSatisfy(known.contains))
    }

    func testPlaceName() {
        XCTAssertEqual(AutofillPlace(sites: ["https://www.Exemple.fr:8443/a?b"]).name, "exemple.fr")
        XCTAssertEqual(AutofillPlace(sites: ["exemple.fr"]).name, "exemple.fr")
        XCTAssertEqual(AutofillPlace(app: "Banque").name, "Banque")
        XCTAssertNil(AutofillPlace().name)
    }
}
