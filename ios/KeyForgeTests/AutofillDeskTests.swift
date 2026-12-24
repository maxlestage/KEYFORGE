import Foundation
import XCTest
@testable import KeyForge

/// Ce que voit l'extension de remplissage sur un appareil simulé.
final class FakeExtension: @unchecked Sendable {
    let device: FakeDevice
    var accepts = true
    var isVerified = true
    /// Une Secure Enclave qui ne rend rien.
    var protector: any KeyProtector = FakeProtector()
    private(set) var requests: [String] = []
    private(set) var published: [[AutofillIdentity]] = []

    init(_ device: FakeDevice) {
        self.device = device
        device.cut.launch()
    }

    /// Un dossier temporaire à elle, dont il ne doit rien rester.
    var workspace: URL { device.folder.url.deletingLastPathComponent().appendingPathComponent("tmp", isDirectory: true) }

    func leftovers() -> [String] {
        (try? FileManager.default.contentsOfDirectory(atPath: workspace.path)) ?? []
    }

    func desk() -> AutofillDesk {
        var old = KeyForge1Reader()
        old.vault = device.oldVault
        old.keys = device.oldKeys
        old.cloud = LegacyCloudVault(vault: device.account.oldVault, key: device.account.oldKey)
        old.workspace = workspace
        return AutofillDesk(AutofillDesk.Services(
            keys: device.shared, exchange: device.autofill, keyForge1: old,
            authenticate: { [self] reason in
                requests.append(reason)
                return accepts ? AutofillOwner(protector: protector, isVerified: isVerified) : nil
            },
            publish: { [self] in published.append($0) }
        ))
    }

    var owner: AutofillOwner { AutofillOwner(protector: protector, isVerified: isVerified) }
}

extension XCTestCase {
    /// Un appareil avec un coffre, une entrée « Banque » pour banque.fr, et son instantané.
    func deviceWithBank(protected: Bool = true) throws -> (FakeDevice, UUID) {
        let device = try FakeDevice(self)
        let keeper = device.launch()
        try keeper.open(.create, with: protected ? .owner : .none)
        let id = try keeper.add("Banque", password: "hunter2", site: "https://www.banque.fr/login")
        _ = keeper.settle()
        keeper.close()
        return (device, id)
    }

    func assertTrouble<T>(
        _ trouble: AutofillTrouble, file: StaticString = #filePath, line: UInt = #line, _ work: () async throws -> T
    ) async {
        do {
            _ = try await work()
            XCTFail("refus attendu", file: file, line: line)
        } catch {
            XCTAssertEqual(error as? AutofillTrouble, trouble, "\(error)", file: file, line: line)
        }
    }
}

/// L'extension contre le vrai cœur : l'instantané écrit par l'app, les dépôts que l'app verse.
final class AutofillDeskTests: XCTestCase {
    private let creation = PasskeyRequest(
        relyingParty: "banque.fr", username: "ada", userHandle: Data([9, 8]), algorithms: [-7]
    )

    private func openedDesk(_ device: FakeDevice) async throws -> (AutofillDesk, FakeExtension) {
        let fake = FakeExtension(device), desk = fake.desk()
        try await desk.open(with: fake.owner)
        return (desk, fake)
    }

    /// Un lancement de l'app, qui verse les dépôts.
    private func appOpens<T>(_ device: FakeDevice, _ body: (KeyForgeSession) throws -> T) throws -> T {
        let keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        _ = keeper.settle()
        defer { keeper.close() }
        XCTAssertEqual(try device.autofill.depositIDs(), [])
        XCTAssertEqual(keeper.refusedDeposits, [])
        return try keeper.use(.none, body)
    }

    // MARK: Remplir

    func testFillsOnlyItsSite() async throws {
        let (device, id) = try deviceWithBank()
        let (desk, _) = try await openedDesk(device)
        let list = try await desk.list(.password, for: ["https://banque.fr/x"], matching: "")
        XCTAssertEqual(list.suggested.map(\.id), [id])
        let credential = try await desk.credential(id, for: .services(["banque.fr"]))
        XCTAssertEqual(credential, AutofillCredential(user: "ada", password: "hunter2"))

        let elsewhere = try await desk.list(.password, for: ["banque.fr.mal.fr"], matching: "")
        XCTAssertEqual(elsewhere.suggested, [])
        XCTAssertEqual(elsewhere.others.map(\.id), [id])
        do {
            _ = try await desk.credential(id, for: .services(["banque.fr.mal.fr"]))
            XCTFail("un autre site a reçu le mot de passe")
        } catch let error as KeyForgeError {
            XCTAssertEqual(error.code, .refused)
        }
        let filtered = try await desk.list(.password, for: ["banque.fr"], matching: "rien")
        XCTAssertEqual(filtered, AutofillList(suggested: [], others: []))
        await desk.close()
        await assertTrouble(.closed) { try await desk.credential(id, for: .services(["banque.fr"])) }
    }

    /// Un code à compteur ne sort qu'après son dépôt, et ne sort qu'une fois.
    func testFavoritesComeFirst() async throws {
        let (device, _) = try deviceWithBank()
        let keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        let second = try keeper.add("Zèbre", site: "banque.fr")
        try keeper.add("Abeille", site: "abeille.fr")
        let far = try keeper.add("Yack", site: "yack.fr")
        try keeper.use(.entries) { _ = try $0.setFavorite(ids: [second, far], favorite: true) }
        _ = keeper.settle()
        keeper.close()
        let screen = FakeExtension(device), desk = screen.desk()
        try await desk.open(with: screen.owner)
        let list = try await desk.list(.password, for: ["banque.fr"], matching: "")
        XCTAssertEqual(list.suggested.map(\.title), ["Zèbre", "Banque"])
        XCTAssertEqual(list.suggested.map(\.favorite), [true, false])
        XCTAssertEqual(list.others.map(\.title), ["Yack", "Abeille"])
        XCTAssertEqual(list.others.map(\.favorite), [true, false])
    }

    func testCounterCode() async throws {
        let (device, _) = try deviceWithBank()
        let keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        let id = try keeper.use(.entries) { session in
            var login = Login(username: "ada", password: "x", urls: ["jeton.fr"])
            login.otp = "otpauth://hotp/Jeton:ada?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0"
            let item = newItem(vault: try session.vaults()[0].id, title: "Jeton", payload: .login(login))
            _ = try session.saveItem(item: item)
            return item.id
        }
        _ = keeper.settle()
        keeper.close()

        let (desk, _) = try await openedDesk(device)
        let site = AutofillDestination.services(["jeton.fr"])
        let shown = try await desk.currentCode(id, for: site)
        XCTAssertEqual(shown, .onDemand)
        XCTAssertEqual(try device.autofill.depositIDs(), [])
        // Les vecteurs de la RFC 4226.
        let first = try await desk.code(id, for: site)
        XCTAssertEqual(first, "755224")
        XCTAssertEqual(try device.autofill.depositIDs().count, 1)

        // Une autre extension, avant que l'app ne revienne : le code suivant.
        let (other, _) = try await openedDesk(device)
        device.exchange.ignoresWrites = true
        do {
            _ = try await other.code(id, for: site)
            XCTFail("un code dont le dépôt n'est pas rangé a été rendu")
        } catch {
            XCTAssertEqual(error as? KeychainItemsError, .notReadBack)
        }
        await assertTrouble(.closed) { try await other.code(id, for: site) }
        device.exchange.ignoresWrites = false
        try await other.open(with: FakeExtension(device).owner)
        let second = try await other.code(id, for: site)
        XCTAssertEqual(second, "287082")
        XCTAssertEqual(try appOpens(device) { try $0.nextCode(id: id).value }, "359152")
    }

    // MARK: Enregistrer

    func testSavedPasswordReachesTheVault() async throws {
        let (device, id) = try deviceWithBank()
        let (desk, _) = try await openedDesk(device)
        let update = SaveRequest(service: "banque.fr", username: "ADA", password: "nouveau")
        guard case .update(let entry) = try await desk.plan(update) else { return XCTFail("mise à jour attendue") }
        XCTAssertEqual(entry.id, id)
        try await desk.save(update)
        try await desk.save(SaveRequest(service: "forum.fr", username: "ada", password: "secret", title: "Forum"))
        let again = try await desk.plan(update)
        XCTAssertEqual(again, .unchanged)
        try await desk.save(update)
        XCTAssertEqual(try device.autofill.depositIDs().count, 2)

        // Une autre extension les voit avant l'app.
        let (other, _) = try await openedDesk(device)
        let credential = try await other.credential(id, for: .services(["banque.fr"]))
        XCTAssertEqual(credential.password, "nouveau")

        try appOpens(device) { session in
            XCTAssertEqual(try session.titles(), ["Banque", "Forum"])
            XCTAssertEqual(try session.password(id), "nouveau")
            XCTAssertEqual(try session.revisions(id: id).count, 1, "l'ancien mot de passe est dans l'historique")
        }
    }

    /// Une app sans site : jamais de mise à jour par ressemblance, jamais deux fois la même entrée.
    func testAppWithoutSite() async throws {
        let (device, _) = try deviceWithBank()
        let (desk, _) = try await openedDesk(device)
        let request = SaveRequest(service: "", username: " ada ", password: "hunter2", title: "Banque")
        let known = try await desk.plan(request)
        XCTAssertEqual(known, .unchanged)
        let other = SaveRequest(service: "", username: "ada", password: "autre", title: "Banque")
        let new = try await desk.plan(other)
        XCTAssertEqual(new, .add(title: "Banque"))
        try await desk.save(other)
        try await desk.save(other)
        XCTAssertEqual(try device.autofill.depositIDs().count, 1)
    }

    func testSilentSave() async throws {
        let update = SaveRequest(service: "banque.fr", username: "ada", password: "nouveau")
        let new = SaveRequest(service: "forum.fr", username: "ada", password: "x")
        // La clé gardée par la Secure Enclave : il faut l'écran.
        let (locked, _) = try deviceWithBank()
        var saved = await FakeExtension(locked).desk().saveSilently(new, mayReplace: true)
        XCTAssertFalse(saved)
        XCTAssertEqual(try locked.autofill.depositIDs(), [])

        let (device, _) = try deviceWithBank(protected: false)
        let desk = FakeExtension(device).desk()
        saved = await desk.saveSilently(update, mayReplace: false)
        XCTAssertFalse(saved, "aucun mot de passe remplacé sans accord")
        XCTAssertEqual(try device.autofill.depositIDs(), [])
        for (request, count) in [(new, 1), (new, 1), (update, 2), (update, 2)] {
            saved = await desk.saveSilently(request, mayReplace: true)
            XCTAssertTrue(saved)
            XCTAssertEqual(try device.autofill.depositIDs().count, count)
        }
        device.exchange.ignoresWrites = true
        saved = await desk.saveSilently(
            SaveRequest(service: "x.fr", username: "ada", password: "x"), mayReplace: true
        )
        XCTAssertFalse(saved, "ce qui n'est pas relu n'est pas enregistré")
    }

    // MARK: Passkeys

    func testPasskeyIsKeptBeforeTheSiteKnowsIt() async throws {
        let (device, _) = try deviceWithBank()
        let (desk, fake) = try await openedDesk(device)
        device.exchange.ignoresWrites = true
        do {
            _ = try await desk.createPasskey(creation, requiresVerification: true, verified: true)
            XCTFail("une passkey dont le dépôt n'est pas relu a été rendue")
        } catch {
            XCTAssertEqual(error as? KeychainItemsError, .notReadBack)
        }
        device.exchange.ignoresWrites = false

        try await desk.open(with: fake.owner)
        let created = try await desk.createPasskey(creation, requiresVerification: true, verified: true)
        XCTAssertEqual(try device.autofill.depositIDs().count, 1)
        XCTAssertFalse(created.attestationObject.isEmpty)
        // UP, UV, BE, AT ; pas BS : rien n'est synchronisé.
        XCTAssertEqual([UInt8](created.authenticatorData)[32], 0x4D)

        // Une autre extension s'en sert aussitôt, puis encore une fois l'app passée.
        let demand = PasskeyDemand(
            relyingParty: "banque.fr", clientDataHash: Data(repeating: 7, count: 32),
            allowed: [created.credentialId], requiresVerification: true
        )
        for _ in 0..<2 {
            let (other, _) = try await openedDesk(device)
            let choices = try await other.passkeys(for: demand)
            XCTAssertEqual(choices.map(\.credentialId), [created.credentialId])
            let answer = try await other.signIn(with: created.credentialId, to: demand, verified: true)
            XCTAssertEqual(answer.userHandle, SecretBytes(Data([9, 8])))
            XCTAssertEqual([UInt8](answer.authenticatorData)[32], 0x0D)
            XCTAssertFalse(answer.signature.isEmpty)
            XCTAssertEqual(try appOpens(device) { try $0.titles().count }, 2)
        }

        // Le site l'exclut : aucune autre n'est créée.
        let (last, _) = try await openedDesk(device)
        var excluded = creation
        excluded.excluded = [created.credentialId]
        do {
            _ = try await last.createPasskey(excluded, requiresVerification: false, verified: true)
            XCTFail("doublon créé")
        } catch let error as KeyForgeError {
            XCTAssertEqual(error.code, .alreadyExists)
        }
        XCTAssertEqual(try device.autofill.depositIDs(), [])
    }

    func testPasskeyRefusals() async throws {
        let (device, _) = try deviceWithBank()
        let (desk, _) = try await openedDesk(device)
        await assertTrouble(.verificationImpossible) {
            try await desk.createPasskey(self.creation, requiresVerification: true, verified: false)
        }
        let created = try await desk.createPasskey(creation, requiresVerification: false, verified: false)
        XCTAssertEqual([UInt8](created.authenticatorData)[32] & 0x04, 0, "personne n'a été vérifié : ne pas le prétendre")
        var demand = PasskeyDemand(relyingParty: "banque.fr", clientDataHash: Data(repeating: 1, count: 32))
        demand.requiresVerification = true
        await assertTrouble(.verificationImpossible) {
            try await desk.signIn(with: created.credentialId, to: demand, verified: false)
        }
        demand.relyingParty = "autre.fr"
        await assertTrouble(.passkeyGone) {
            try await desk.signIn(with: created.credentialId, to: demand, verified: true)
        }
        demand.relyingParty = "banque.fr"
        demand.allowed = [Data([1])]
        await assertTrouble(.passkeyGone) {
            try await desk.signIn(with: created.credentialId, to: demand, verified: true)
        }
    }

    // MARK: Ce qui manque

    func testTroubles() async throws {
        let empty = FakeExtension(try FakeDevice(self))
        await assertTrouble(.neverOpened) { try await empty.desk().open(with: empty.owner) }
        XCTAssertEqual(empty.leftovers(), [])

        var (device, _) = try deviceWithBank()
        var fake = FakeExtension(device)
        let kept = device.shared.items
        device.shared.items = [:]
        await assertTrouble(.keyMissing) { try await fake.desk().open(with: fake.owner) }
        // Une autre clé.
        var other = kept
        other["autofill"] = Data([1]) + Data(repeating: 3, count: 32)
        device.shared.items = other
        await assertTrouble(.snapshotUnreadable) { try await fake.desk().open(with: fake.owner) }
        device.shared.items = kept
        device.exchange.items["snapshot"] = Data([1, 2, 3])
        await assertTrouble(.snapshotUnreadable) { try await fake.desk().open(with: fake.owner) }
        // L'app refait l'instantané : rien n'était perdu.
        XCTAssertEqual(try appOpens(device) { try $0.titles() }, ["Banque"])
        let (desk, _) = try await openedDesk(device)
        let list = try await desk.list(.password, for: ["banque.fr"], matching: "")
        XCTAssertEqual(list.suggested.count, 1)

        // La clé perdue seule : l'app en refait une.
        (device, _) = try deviceWithBank()
        fake = FakeExtension(device)
        device.shared.items = [:]
        XCTAssertEqual(try appOpens(device) { try $0.titles() }, ["Banque"])
        try await fake.desk().open(with: fake.owner)
    }

    /// Un trousseau en panne n'est jamais pris pour un trousseau vide.
    func testSilentKeychain() async throws {
        let (device, _) = try deviceWithBank()
        let fake = FakeExtension(device), desk = fake.desk()
        device.exchange.readsFail = true
        do {
            try await desk.open(with: fake.owner)
            XCTFail("ouvert sans rien lire")
        } catch {
            XCTAssertTrue(error is MemoryKeychain.Failure)
        }
        let asks = await desk.needsAuthentication()
        XCTAssertTrue(asks)
    }

    /// Un dépôt illisible n'empêche rien, et reste là.
    func testUnreadableDeposit() async throws {
        let (device, _) = try deviceWithBank()
        try device.autofill.add(AutoFillDeposit(id: UUID(), data: Data([1, 2, 3])))
        let (desk, _) = try await openedDesk(device)
        let isUnreadable = try await desk.hasUnreadableDeposits()
        XCTAssertTrue(isUnreadable)
        let list = try await desk.list(.password, for: ["banque.fr"], matching: "")
        XCTAssertEqual(list.suggested.count, 1)
        XCTAssertEqual(try device.autofill.depositIDs().count, 1)
    }

    /// Le renouvellement des clés, coupé après chaque geste : l'extension remplit toujours, et ce
    /// qu'elle enregistre alors arrive dans le coffre.
    func testRenewalCutAnywhere() async throws {
        /// L'app tuée pendant le renouvellement : son coffre se ferme avec elle.
        func renew(_ device: FakeDevice, killedAfter limit: Int) throws {
            let keeper = device.launch(killedAfter: limit)
            try keeper.open(.unlock, with: .owner)
            try? keeper.renewKeys(with: FakeProtector())
        }
        let (model, _) = try deviceWithBank()
        let keeper = model.launch()
        try keeper.open(.unlock, with: .owner)
        let before = model.cut.count
        try keeper.renewKeys(with: FakeProtector())
        let total = model.cut.count
        for limit in before...total {
            let (device, id) = try deviceWithBank()
            try renew(device, killedAfter: limit)
            let (desk, _) = try await openedDesk(device)
            let credential = try await desk.credential(id, for: .services(["banque.fr"]))
            XCTAssertEqual(credential.password, "hunter2", "coupé après \(limit) gestes")
            try await desk.save(SaveRequest(service: "forum.fr", username: "ada", password: "x"))
            let created = try await desk.createPasskey(creation, requiresVerification: true, verified: true)
            try appOpens(device) { session in
                XCTAssertEqual(try session.titles(), ["Banque", "Banque", "forum.fr"], "coupé après \(limit) gestes")
                let passkeys = try session.autofillIdentities().filter {
                    if case .passkey(created.credentialId, _) = $0.kind { true } else { false }
                }
                XCTAssertEqual(passkeys.count, 1)
            }
        }
    }

    // MARK: KeyForge 1

    func testKeyForge1StillFills() async throws {
        for (sealed, wrapped) in [(true, true), (true, false)] {
            let device = try FakeDevice(self)
            try device.installKeyForge1("vault-v2.sealed.txt", sealed: sealed, wrapped: wrapped)
            let before = (device.oldVault.items, device.oldKeys.items)
            let fake = FakeExtension(device), desk = fake.desk()
            let asks = await desk.needsAuthentication()
            XCTAssertEqual(asks, wrapped)
            try await desk.open(with: fake.owner)
            let isOld = await desk.isKeyForge1
            XCTAssertTrue(isOld)
            for entry in try Vectors.expected("vault-v2") where !entry.password.isEmpty {
                let credential = try await desk.credential(entry.id, for: .chosenByUser)
                XCTAssertEqual(credential.password.value, entry.password)
            }
            let list = try await desk.list(.password, for: ["banque.example"], matching: "")
            XCTAssertEqual(list.suggested.map(\.title), ["Banque Élégante"])

            // En lecture seule.
            let request = SaveRequest(service: "x.fr", username: "a", password: "b")
            await assertTrouble(.upgradePending) { try await desk.plan(request) }
            await assertTrouble(.upgradePending) { try await desk.save(request) }
            await assertTrouble(.upgradePending) {
                try await desk.createPasskey(self.creation, requiresVerification: false, verified: true)
            }
            let saved = await desk.saveSilently(request, mayReplace: true)
            XCTAssertFalse(saved)
            XCTAssertEqual(device.exchange.items, [:])
            XCTAssertEqual(device.shared.items, [:])
            XCTAssertEqual(fake.leftovers(), [], "la base jetable est effacée")
            XCTAssertEqual(device.oldVault.items, before.0)
            XCTAssertEqual(device.oldKeys.items, before.1)
        }
    }

    /// Les deux coffres de KeyForge 1, comme il les fusionnait ; l'un illisible, l'autre suffit.
    func testKeyForge1Cloud() async throws {
        func opened(_ prepare: (FakeDevice) throws -> Void) async throws -> Int {
            let device = try FakeDevice(self)
            try prepare(device)
            let (desk, fake) = try await openedDesk(device)
            let list = try await desk.list(.password, for: [], matching: "")
            XCTAssertEqual(fake.leftovers(), [])
            return list.others.count
        }
        let both = try await opened {
            try $0.installKeyForge1("merge-local.sealed.txt")
            try $0.installKeyForge1Cloud("merge-cloud.sealed.txt")
        }
        XCTAssertEqual(both, try Vectors.expected("merge").filter { !$0.password.isEmpty }.count)
        let cloud = try await opened { try $0.installKeyForge1Cloud("merge-cloud.sealed.txt") }
        XCTAssertGreaterThan(cloud, 0)
        let local = try await opened {
            try $0.installKeyForge1("merge-local.sealed.txt")
            $0.account.oldVault.items["icloud"] = Data("illisible".utf8)
            $0.account.oldKey.items["icloud"] = Data(repeating: 1, count: 32)
        }
        XCTAssertGreaterThan(local, 0)

        // Rien de lisible : une erreur, jamais un coffre vide.
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-v2.sealed.txt", key: [UInt8](repeating: 4, count: 32))
        let fake = FakeExtension(device)
        do {
            try await fake.desk().open(with: fake.owner)
            XCTFail("un coffre illisible a été ouvert")
        } catch is KeyForgeError {}
        XCTAssertEqual(fake.leftovers(), [])
    }

    /// L'app coupée pendant la reprise n'a pas laissé d'instantané : l'ancien coffre sert encore. Une
    /// fois l'instantané écrit, l'ancien coffre ne sert plus.
    func testKeyForge1UntilTheSnapshot() async throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-50.sealed.txt")
        let keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        let (before, _) = try await openedDesk(device)
        let wasOld = await before.isKeyForge1
        XCTAssertTrue(wasOld)
        _ = keeper.settle()
        keeper.close()
        XCTAssertFalse(device.oldVault.items.isEmpty)
        let (after, _) = try await openedDesk(device)
        let isOld = await after.isKeyForge1
        XCTAssertFalse(isOld)
    }
}
