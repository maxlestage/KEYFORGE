import XCTest
@testable import KeyForge

/// Le coffre tel que les vues s'en servent, contre le vrai cœur.
final class VaultStoreTests: XCTestCase {
    private let active = ItemQuery(filter: ItemFilter(state: .active), sort: .title)
    private let trashed = ItemQuery(filter: ItemFilter(state: .trashed), sort: .title)

    private func login(_ password: String = "secret", site: String = "exemple.fr", otp: SecretString? = nil) -> Payload {
        .login(Login(username: "ada", password: SecretString(password), urls: [site], otp: otp))
    }

    /// Un coffre ouvert, dans une installation neuve.
    @MainActor
    private func started(_ device: FakeDevice, _ owner: FakeOwner = FakeOwner()) async -> (VaultStore, AppSettings) {
        let (store, settings) = device.store(owner)
        let isOpen = await store.proceed(with: .start)
        XCTAssertTrue(isOpen)
        return (store, settings)
    }

    /// Laisse la file vider ce qui attend, puis relit l'état.
    @MainActor
    private func locked(_ store: VaultStore) async {
        store.lock()
        await store.refresh()
        XCTAssertEqual(store.phase, .closed)
    }

    private func assertThrows<T>(
        _ code: ErrorCode, line: UInt = #line, _ body: () async throws -> T
    ) async {
        do {
            _ = try await body()
            XCTFail("aucune erreur", line: line)
        } catch {
            XCTAssertEqual((error as? KeyForgeError)?.code, code, "\(error)", line: line)
        }
    }

    // MARK: Coffre

    @MainActor
    func testItemsAndVaults() async throws {
        let (store, _) = await started(try FakeDevice(self))
        let id = try await store.add(title: "Épicerie", payload: login("un"), notes: "note")
        let other = try await store.add(title: "Banque", payload: login("deux"))
        var titles = try await store.items(active).map(\.title)
        XCTAssertEqual(titles, ["Banque", "Épicerie"])
        var search = active
        search.text = "EPICERIE"
        titles = try await store.items(search).map(\.title)
        XCTAssertEqual(titles, ["Épicerie"])

        var item = try await store.item(id)
        XCTAssertEqual(item.notes, "note")
        item.payload = login("trois")
        let revision = store.revision
        try await store.save(item)
        XCTAssertGreaterThan(store.revision, revision)
        let versions = try await store.revisions(of: id)
        XCTAssertEqual(versions.count, 1)
        let old = try await store.revision(versions[0].id)
        XCTAssertEqual(old.payload, login("un").dated(like: old.payload))
        try await store.restoreRevision(versions[0].id)
        let password = try await store.read { try $0.password(id) }
        XCTAssertEqual(password, "un")

        try await store.setFavorite([id], true)
        try await store.trash([other])
        XCTAssertEqual(store.vaults.map(\.trashed), [1])
        var trash = try await store.items(trashed)
        XCTAssertEqual(trash.map(\.id), [other])
        try await store.restore([other])
        try await store.trash([other])
        try await store.purge([other])
        trash = try await store.items(trashed)
        XCTAssertEqual(trash, [])

        let work = try await store.createVault(VaultDetails(name: "Travail"))
        try await store.move([id], to: work)
        XCTAssertEqual(store.vaults.map(\.details.name).last, "Travail")
        XCTAssertEqual(store.vaults.map(\.active), [0, 1])
        try await store.deleteVault(work)
        XCTAssertEqual(store.vaults.count, 1)
    }

    @MainActor
    func testCodes() async throws {
        let (store, _) = await started(try FakeDevice(self))
        let secret: SecretString = "otpauth://totp/a?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=8"
        let id = try await store.add(title: "A", payload: login(otp: secret))
        guard case .timed(let code, let remaining, 30) = try await store.code(id) else { return XCTFail("code") }
        XCTAssertEqual(code.value.count, 8)
        XCTAssertTrue((1...30).contains(remaining))
        let counter = try await store.add(
            title: "B", payload: .otp(Otp(uri: "otpauth://hotp/a?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0"))
        )
        let codes = [try await store.nextCode(counter), try await store.nextCode(counter)]
        XCTAssertEqual(codes, ["755224", "287082"])
    }

    @MainActor
    func testLockingForgets() async throws {
        let owner = FakeOwner()
        let device = try FakeDevice(self)
        let (store, _) = await started(device, owner)
        let id = try await store.add(title: "Banque", payload: login())
        store.lock()
        XCTAssertEqual(store.phase, .closed)
        XCTAssertEqual(store.vaults, [])
        await assertThrows(.locked) { try await store.item(id) }
        // Une lecture déjà partie quand le coffre se ferme ne rend rien non plus.
        await store.refresh()
        _ = await store.unlock()
        let hasStarted = DispatchSemaphore(value: 0), mayEnd = DispatchSemaphore(value: 0)
        let reading = Task {
            try await store.read { session in
                hasStarted.signal()
                mayEnd.wait()
                return try session.item(id: id)
            }
        }
        await eventually("lecture partie") { hasStarted.wait(timeout: .now()) == .success }
        store.lock()
        mayEnd.signal()
        await assertThrows(.locked) { try await reading.value }
        await store.refresh()
        XCTAssertEqual(store.status?.state, .closed(nil))

        // Refuser de s'authentifier laisse le coffre fermé, et s'inscrit au journal ensuite.
        owner.accepts = false
        var isOpen = await store.unlock()
        XCTAssertFalse(isOpen)
        XCTAssertEqual(store.phase, .closed)
        owner.accepts = true
        isOpen = await store.unlock()
        XCTAssertTrue(isOpen)
        let refused = try await store.read { try $0.journal(filter: JournalFilter(kinds: [.unlockFailed])).count }
        XCTAssertEqual(refused, 1)
        let titles = try await store.items(active).map(\.title)
        XCTAssertEqual(titles, ["Banque"])
        // La génération rangée suit la base.
        let generation = try await store.read { try $0.generation() }
        XCTAssertEqual(try device.ring.generation(), generation)
    }

    @MainActor
    func testUnlockNeverCreates() async throws {
        let device = try FakeDevice(self)
        let (store, _) = device.store()
        let isOpen = await store.unlock()
        XCTAssertFalse(isOpen)
        XCTAssertEqual(store.phase, .closed)
        XCTAssertEqual(store.status?.state, .fresh(.none))
        XCTAssertEqual(try device.folder.status(), .new)
    }

    /// Une seule authentification pour toute la mise à jour.
    @MainActor
    func testUpgradeAsksOnce() async throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-v2.sealed.txt", wrapped: true)
        try device.installIdentity()
        let owner = FakeOwner()
        var (store, _) = device.store(owner)
        var isOpen = await store.unlock()
        XCTAssertTrue(isOpen)
        XCTAssertEqual(owner.requests, 1)
        XCTAssertEqual(store.upgradeReport?.verified, true)
        await eventually("clés dans l'enclave") { store.status?.protection == .secureEnclave }
        await locked(store)

        (store, _) = device.store(owner)
        isOpen = await store.unlock()
        XCTAssertTrue(isOpen)
        XCTAssertEqual(owner.requests, 2)
        XCTAssertNil(store.upgradeReport)
        await eventually("ancien coffre effacé") { device.oldVault.items.isEmpty && device.oldKeys.items.isEmpty }
    }

    /// Une reprise impossible s'explique, et se contourne si l'utilisateur l'accepte.
    @MainActor
    func testFailedUpgradeOffersChoices() async throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-v2.sealed.txt", key: randomBytes(32))
        let (store, _) = device.store()
        var isOpen = await store.unlock()
        XCTAssertFalse(isOpen)
        XCTAssertEqual(store.status?.state, .blocked(.oldDataUnreadable(.vault)))
        XCTAssertEqual(store.status?.message?.isEmpty, false)
        XCTAssertEqual(store.status?.choices, [.retry, .continueWithout(.vault), .exportReport])
        let report = await store.diagnosis()
        XCTAssertTrue(report.contains("oldDataUnreadable"))
        isOpen = await store.proceed(with: .retry)
        XCTAssertFalse(isOpen)
        isOpen = await store.proceed(with: .continueWithout(.vault))
        XCTAssertTrue(isOpen)
        XCTAssertFalse(device.oldVault.items.isEmpty)
    }

    // MARK: Coffre fermé

    /// Ajouter depuis le générateur : le coffre reste fermé.
    @MainActor
    func testAddWhileClosed() async throws {
        let device = try FakeDevice(self), owner = FakeOwner()
        let (store, settings) = device.store(owner)
        settings.biometricLock = false
        // Pas encore de coffre : il est créé, sans rien demander.
        try await store.add(title: "Un", payload: login())
        XCTAssertEqual(store.phase, .closed)
        XCTAssertEqual(owner.requests, 0)
        XCTAssertEqual(store.status?.state, .closed(nil))
        try await store.add(title: "Deux", payload: login())
        XCTAssertEqual(owner.requests, 0)
        XCTAssertEqual(device.suggestions.identities.count, 2, "l'extension les connaît déjà")

        // Clés dans la Secure Enclave : il faut s'authentifier, et refuser n'ajoute rien.
        let isOn = await store.setBiometricLock(true)
        XCTAssertTrue(isOn)
        XCTAssertEqual(store.status?.protection, .secureEnclave)
        owner.accepts = false
        do {
            try await store.add(title: "Trois", payload: login())
            XCTFail("refusé")
        } catch { XCTAssertEqual(error as? VaultStoreError, .authenticationRefused) }
        owner.accepts = true
        let requests = owner.requests
        try await store.add(title: "Quatre", payload: login())
        XCTAssertEqual(owner.requests, requests + 1)
        XCTAssertEqual(store.phase, .closed)

        _ = await store.unlock()
        let titles = try await store.items(active).map(\.title)
        XCTAssertEqual(titles, ["Deux", "Quatre", "Un"])
    }

    @MainActor
    func testAddRefusesBrokenVault() async throws {
        let device = try FakeDevice(self)
        var (store, _) = await started(device)
        await locked(store)
        try FileManager.default.removeItem(at: device.folder.database)
        (store, _) = device.store()
        do {
            try await store.add(title: "Un", payload: login())
            XCTFail("ajouté dans un coffre disparu")
        } catch { XCTAssertEqual((error as? StartupError)?.trouble, .databaseMissing) }
        XCTAssertFalse(FileManager.default.fileExists(atPath: device.folder.database.path))
    }

    // MARK: Verrouillage biométrique

    @MainActor
    func testBiometricLock() async throws {
        let device = try FakeDevice(self), owner = FakeOwner()
        let (store, settings) = await started(device, owner)
        await eventually("prêt") { store.status?.protection == .secureEnclave }
        owner.accepts = false
        var isDone = await store.setBiometricLock(false)
        XCTAssertFalse(isDone)
        XCTAssertTrue(settings.biometricLock)
        owner.accepts = true
        isDone = await store.setBiometricLock(false)
        XCTAssertTrue(isDone && !settings.biometricLock)
        XCTAssertEqual(store.status?.protection, .keychain)
        await locked(store)
        // Plus rien n'est demandé.
        let requests = owner.requests
        let isOpen = await store.unlock()
        XCTAssertTrue(isOpen)
        XCTAssertEqual(owner.requests, requests)

        // Sans code sur l'appareil, le réglage attend, et les clés suivent dès que c'est possible.
        owner.canProtectKeys = false
        isDone = await store.setBiometricLock(true)
        XCTAssertTrue(isDone)
        XCTAssertNotNil(store.protectionProblem)
        XCTAssertEqual(store.status?.protection, .keychain)
        await locked(store)
        owner.canProtectKeys = true
        _ = await store.unlock()
        await eventually("clés protégées") { store.status?.protection == .secureEnclave }
        XCTAssertNil(store.protectionProblem)
    }

    @MainActor
    func testRenewKeys() async throws {
        let device = try FakeDevice(self)
        let (store, _) = await started(device)
        try await store.add(title: "Banque", payload: login())
        await eventually("prêt") { store.status?.protection == .secureEnclave }
        let old = try device.ring.current(with: FakeProtector())
        try await store.renewKeys()
        XCTAssertNotEqual(try device.ring.current(with: FakeProtector()), old)
        await locked(store)
        _ = await store.unlock()
        let titles = try await store.items(active).map(\.title)
        XCTAssertEqual(titles, ["Banque"])
    }

    // MARK: Arrière-plan et délais

    @MainActor
    func testBackground() async throws {
        let device = try FakeDevice(self), owner = FakeOwner()
        let (store, settings) = await started(device, owner)
        try await store.add(title: "Banque", payload: login())
        // Sans délai accordé, quitter l'app verrouille.
        var policy = settings.policy
        policy.backgroundLock = 0
        try await store.setPolicy(policy)
        store.enterBackground()
        XCTAssertEqual(store.phase, .closed)
        await store.enterForeground()
        XCTAssertEqual(device.suggestions.identities.count, 1, "l'instantané est fait avant de fermer")

        _ = await store.unlock()
        policy.backgroundLock = 60
        try await store.setPolicy(policy)
        let requests = owner.requests
        store.enterBackground()
        XCTAssertEqual(store.phase, .suspended)
        await assertThrows(.locked) { try await store.items(self.active) }
        await store.enterForeground()
        XCTAssertEqual(store.phase, .open)
        XCTAssertEqual(owner.requests, requests, "revenir à temps ne redemande rien")
        let titles = try await store.items(active).map(\.title)
        XCTAssertEqual(titles, ["Banque"])
    }

    /// Repartir, revenir ou verrouiller pendant la réouverture : le coffre finit dans l'état demandé en
    /// dernier, et ce qu'il dit de lui est vrai.
    @MainActor
    func testReopeningIsInterrupted() async throws {
        let device = try FakeDevice(self)
        let (store, settings) = await started(device)
        try await store.add(title: "Banque", payload: login())
        var policy = settings.policy
        policy.backgroundLock = 60
        try await store.setPolicy(policy)

        // Verrouillé pendant qu'il se rouvre : il reste fermé, ici comme dans le cœur. L'ordre des deux
        // dans la file n'est pas certain : plusieurs essais.
        var returning = Task {}
        for _ in 0..<10 {
            store.enterBackground()
            returning = Task { await store.enterForeground() }
            await Task.yield()
            XCTAssertEqual(store.phase, .suspended)
            store.lock()
            await returning.value
            XCTAssertEqual(store.phase, .closed)
            XCTAssertTrue(store.vaults.isEmpty)
            await store.refresh()
            XCTAssertNoThrow(try VaultKeeper(device.services()).runOnce(with: .owner))
            let isOpen = await store.unlock()
            XCTAssertTrue(isOpen)
        }
        store.lock()

        // Déverrouillé aussitôt après : la fermeture tardive ne le referme pas.
        _ = await store.unlock()
        store.enterBackground()
        returning = Task { await store.enterForeground() }
        await Task.yield()
        store.lock()
        let isOpen = await store.unlock()
        await returning.value
        XCTAssertTrue(isOpen)
        var titles = try await store.items(active).map(\.title)
        XCTAssertEqual(titles, ["Banque"])

        // Deux retours de suite.
        store.enterBackground()
        returning = Task { await store.enterForeground() }
        await Task.yield()
        store.enterBackground()
        await store.enterForeground()
        await returning.value
        XCTAssertEqual(store.phase, .open)
        titles = try await store.items(active).map(\.title)
        XCTAssertEqual(titles, ["Banque"])
    }

    /// Un coffre choisi avant que tout ne se verrouille reçoit quand même l'entrée.
    @MainActor
    func testAddKeepsTheChosenVault() async throws {
        let (store, _) = await started(try FakeDevice(self))
        let work = try await store.createVault(VaultDetails(name: "Travail"))
        let first = try XCTUnwrap(store.vaults.first { $0.id != work }?.id)
        await locked(store)
        let chosen = try await store.add(title: "Un", payload: login(), to: work)
        let lost = try await store.add(title: "Deux", payload: login(), to: UUID())
        _ = await store.unlock()
        var home = try await store.item(chosen).vault
        XCTAssertEqual(home, work)
        home = try await store.item(lost).vault
        XCTAssertEqual(home, first, "un coffre disparu laisse la place au premier")
    }

    /// Couper le verrouillage demande toujours le propriétaire, même si les clés sont encore dans le trousseau.
    @MainActor
    func testTurningTheLockOffAlwaysAsks() async throws {
        let device = try FakeDevice(self), owner = FakeOwner()
        owner.canProtectKeys = false
        let (store, settings) = await started(device, owner)
        await store.refresh()
        XCTAssertEqual(store.status?.protection, .keychain)
        owner.accepts = false
        var isDone = await store.setBiometricLock(false)
        XCTAssertFalse(isDone)
        XCTAssertTrue(settings.biometricLock)
        owner.accepts = true
        isDone = await store.setBiometricLock(false)
        XCTAssertTrue(isDone && !settings.biometricLock)
        XCTAssertEqual(store.status?.protection, .keychain)
    }

    /// La copie de la politique gardée ici a pu vieillir : changer un réglage n'en relâche pas un autre,
    /// durci depuis un autre appareil.
    @MainActor
    func testChangingOneSettingKeepsTheOthers() async throws {
        let device = try FakeDevice(self), owner = FakeOwner()
        let (store, settings) = await started(device, owner)
        await eventually("prêt") { store.status?.protection == .secureEnclave }
        let old = settings.policy
        let strict = privacyLevels()[2].policy
        try await store.change(.shared) { try $0.setPolicy(policy: strict) }
        XCTAssertEqual(settings.policy, old, "pas encore reprise")
        try await store.changePolicy { $0.revealTimeout = 5 }
        var expected = strict
        expected.revealTimeout = 5
        let stored = try await store.read { try $0.policy() }
        XCTAssertEqual(stored, expected)
        XCTAssertEqual(settings.policy, expected)
    }

    /// Quitter l'app pendant l'ouverture : le coffre ne reste pas ouvert derrière.
    @MainActor
    func testBackgroundWhileOpening() async throws {
        let device = try FakeDevice(self)
        let (store, _) = await started(device)
        await locked(store)
        let opening = Task { await store.unlock() }
        await eventually("ouverture") { store.phase == .working(.opening) || store.phase == .open }
        store.enterBackground()
        _ = await opening.value
        XCTAssertEqual(store.phase, .suspended)
        // Fermé pour de bon côté cœur : un autre lancement peut ouvrir la base.
        await store.refresh()
        XCTAssertNoThrow(try VaultKeeper(device.services()).open(.unlock, with: .owner))
    }

    // MARK: Réglages

    @MainActor
    func testSettings() async throws {
        let device = try FakeDevice(self), owner = FakeOwner()
        device.defaults.set(120, forKey: AppSettings.Keys.clipboardExpiry)
        var (store, settings) = device.store(owner)
        // Avant toute ouverture, le générateur sert déjà, avec les réglages de KeyForge 1.
        XCTAssertEqual(settings.policy.clipboardClear, 120)
        settings.haptics = false
        settings.store(PinOptions(length: 9), key: AppSettings.Keys.pinOptions)
        _ = await store.proceed(with: .start)
        await eventually("versés") { settings.unsaved.isEmpty }
        var stored = try await store.read { try $0.preference(preference: .haptics) }
        XCTAssertEqual(stored, "false")

        // Coffre ouvert, un changement suit ; fermé, il attend.
        settings.defaultMode = .pin
        await eventually("versé") { settings.unsaved.isEmpty }
        await locked(store)
        settings.haptics = true
        XCTAssertEqual(settings.unsaved, [.haptics: "true"])
        (store, settings) = device.store(owner)
        XCTAssertEqual(settings.unsaved, [.haptics: "true"])
        _ = await store.unlock()
        await eventually("versé") { settings.unsaved.isEmpty }
        stored = try await store.read { try $0.preference(preference: .haptics) }
        XCTAssertEqual(stored, "true")

        // Affaiblir la politique demande de s'authentifier ; refusé, rien ne change.
        var weaker = settings.policy
        weaker.clipboardClear = 60 * 60
        weaker = try readPolicy(json: try writePolicy(policy: weaker))
        weaker.maskSecrets = false
        owner.accepts = false
        do {
            try await store.setPolicy(weaker)
            XCTFail("politique affaiblie sans authentification")
        } catch { XCTAssertEqual(error as? VaultStoreError, .authenticationRefused) }
        XCTAssertTrue(settings.policy.maskSecrets)
        owner.accepts = true
        try await store.setPolicy(weaker)
        // La copie sert coffre fermé, au lancement suivant.
        XCTAssertEqual(AppSettings(defaults: device.defaults).policy, weaker)
    }

    /// Des options relues à l'identique ne repartent pas vers les autres appareils.
    @MainActor
    func testReloadingOptionsIsNotAChange() throws {
        let device = try FakeDevice(self)
        let settings = AppSettings(defaults: device.defaults)
        let model = GeneratorModel(settings: settings)
        XCTAssertEqual(settings.reconcile([.pinOptions: #"{"futur":1,"length":8}"#]), [:])
        XCTAssertEqual(settings.optionsRevision, 1)
        model.reloadOptions()
        XCTAssertEqual(model.pin.length, 8)
        XCTAssertEqual(settings.unsaved, [:])
        XCTAssertEqual(settings.reconcile([.pinOptions: #"{"futur":1,"length":8}"#]), [:])
    }

    /// Tout de suite après le premier verrouillage, un coffre neuf n'est plus « à créer ».
    @MainActor
    func testRightAfterTheFirstLock() async throws {
        for _ in 0..<10 {
            let (store, _) = try FakeDevice(self).store()
            await store.refresh()
            let isOpen = await store.proceed(with: .start)
            XCTAssertTrue(isOpen)
            store.lock()
            try await store.add(title: "Banque", payload: login())
            store.lock()
            let isOpenAgain = await store.unlock()
            XCTAssertTrue(isOpenAgain)
            let titles = try await store.items(active).map(\.title)
            XCTAssertEqual(titles, ["Banque"])
            store.lock()
        }
    }

    // MARK: Synchronisation

    @MainActor
    func testTwoDevices() async throws {
        let account = FakeAccount()
        let phone = try FakeDevice(self, account: account), tablet = try FakeDevice(self, account: account)
        let (first, phoneSettings) = await started(phone)
        let id = try await first.add(title: "Banque", payload: login())
        phoneSettings.defaultMode = .gibberish
        XCTAssertEqual(first.status?.sync.mode, .off)
        try await first.setSync(true)
        XCTAssertEqual(first.status?.sync.mode, .on)
        XCTAssertNil(first.status?.sync.problem)
        XCTAssertFalse(account.items.items.isEmpty)

        // L'autre appareil rejoint le compte de lui-même.
        let (second, tabletSettings) = tablet.store()
        await second.refresh()
        XCTAssertEqual(second.status?.state, .fresh(.ready))
        let isOpen = await second.proceed(with: .resumeFromCloud)
        XCTAssertTrue(isOpen)
        await eventually("reçu") { (try? await second.items(self.active).map(\.id)) == [id] }
        await eventually("réglages") { tabletSettings.defaultMode == .gibberish }
        // L'état affiché suit les entrées, il ne les précède pas.
        await eventually("fusion datée") { second.status?.sync.mergedAt != nil }

        // Un changement part peu après ; l'autre le voit au retour dans l'app.
        try await second.trash([id])
        try await second.add(title: "Mail", payload: login())
        await eventually("parti") { await first.syncNow(); return (try? await first.items(self.active).map(\.title)) == ["Mail"] }

        // Coupée d'un côté, elle l'est de l'autre, et chacun garde son coffre.
        try await second.setSync(false)
        XCTAssertEqual(account.items.items, [:])
        XCTAssertEqual(account.key.items, [:])
        XCTAssertEqual(second.status?.sync.mode, .off)
        await first.syncNow()
        XCTAssertEqual(first.status?.sync.mode, .off)
        for store in [first, second] {
            let titles = try await store.items(active).map(\.title)
            XCTAssertEqual(titles, ["Mail"])
            let isSyncing = try await store.read { try $0.isSyncing() }
            XCTAssertFalse(isSyncing)
        }
        // Rien ne la réactive.
        try await first.add(title: "Autre", payload: login())
        await first.syncNow()
        XCTAssertEqual(account.items.items, [:])
    }

    /// Des éléments sans leur clé : attendre, puis rejoindre dès qu'elle arrive.
    @MainActor
    func testWaitingForTheKey() async throws {
        let account = FakeAccount()
        let (first, _) = await started(try FakeDevice(self, account: account))
        try await first.add(title: "Banque", payload: login())
        try await first.setSync(true)
        let key = account.key.items
        account.key.items = [:]

        let (second, _) = await started(try FakeDevice(self, account: account))
        try await second.setSync(true)
        XCTAssertEqual(second.status?.sync.mode, .waiting)
        XCTAssertEqual(account.key.items, [:], "aucune autre clé n'est créée")
        account.key.items = key
        await second.syncNow()
        XCTAssertEqual(second.status?.sync.mode, .on)
        let titles = try await second.items(active).map(\.title)
        XCTAssertEqual(titles, ["Banque"])

        // Coupée ailleurs ensuite, ce souhait ancien ne la réactive pas.
        try await first.setSync(false)
        await second.syncNow()
        await second.syncNow()
        XCTAssertEqual(second.status?.sync.mode, .off)
        XCTAssertEqual(account.key.items, [:])
    }

    /// Un appareil encore sous KeyForge 1 rejoint un compte déjà passé à KeyForge 2 : les réglages du
    /// compte l'emportent sur les siens.
    @MainActor
    func testAccountSettingsWin() async throws {
        let account = FakeAccount()
        let (first, settings) = await started(try FakeDevice(self, account: account))
        settings.defaultMode = .gibberish
        try await first.setSync(true)
        let tablet = try FakeDevice(self, account: account)
        try tablet.installKeyForge1("vault-array.sealed.txt")
        tablet.defaults.set("pin", forKey: AppSettings.Keys.defaultMode)
        let (second, own) = tablet.store()
        _ = await second.unlock()
        await eventually("réglages reçus") { own.defaultMode == .gibberish }
        await second.syncNow()
        await first.syncNow()
        XCTAssertEqual(settings.defaultMode, .gibberish)
        XCTAssertEqual(first.vaults.map(\.active).reduce(0, +), 3)
    }

    /// Activer la synchronisation depuis les réglages, coffre fermé.
    @MainActor
    func testSyncWhileClosed() async throws {
        let account = FakeAccount(), device = try FakeDevice(self, account: account)
        let (store, _) = await started(device)
        try await store.add(title: "Banque", payload: login())
        await locked(store)
        try await store.setSync(true)
        XCTAssertEqual(store.phase, .closed)
        XCTAssertEqual(store.status?.sync.mode, .on)
        XCTAssertFalse(account.items.items.isEmpty)
    }

    /// Un trousseau iCloud en panne n'empêche rien, et rien n'est perdu.
    @MainActor
    func testBrokenCloud() async throws {
        let account = FakeAccount(), device = try FakeDevice(self, account: account)
        let (store, _) = await started(device)
        try await store.setSync(true)
        account.items.readsFail = true
        try await store.add(title: "Banque", payload: login())
        await store.syncNow()
        XCTAssertNotNil(store.status?.sync.problem)
        account.items.readsFail = false
        await store.syncNow()
        XCTAssertNil(store.status?.sync.problem)

        // Des éléments d'une version plus récente : signalés, jamais effacés.
        account.items.items["futur"] = Data([99]) + Data(count: 1100)
        await store.syncNow()
        XCTAssertEqual(store.status?.sync.ignored.map(\.name), ["futur"])
        XCTAssertNotNil(account.items.items["futur"])
    }

    /// KeyForge 1 synchronisait, et l'utilisateur coupe : l'ancienne copie part avec, si demandé.
    @MainActor
    func testLeavingKeyForge1Cloud() async throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1Cloud("merge-cloud.sealed.txt")
        var (store, _) = device.store()
        _ = await store.proceed(with: .resumeFromCloud)
        await eventually("synchronisé") { store.status?.sync.mode == .on }
        try await store.setSync(false)
        XCTAssertEqual(store.status?.sync.mode, .off)
        XCTAssertEqual(store.status?.sync.hasOldCopy, true)
        await locked(store)
        // Laissée là, elle est relue, sans réactiver la synchronisation.
        (store, _) = device.store()
        _ = await store.unlock()
        await store.syncNow()
        XCTAssertEqual(store.status?.sync.mode, .off)
        XCTAssertNil(store.status?.sync.oldCopyProblem)
        let count = store.vaults.map(\.active)
        try await store.eraseKeyForge1CloudCopy()
        XCTAssertEqual(store.status?.sync.hasOldCopy, false)
        XCTAssertEqual(store.vaults.map(\.active), count)
    }

    // MARK: Remplissage automatique

    /// Ce que l'extension enregistre entre dans le coffre à l'ouverture suivante.
    @MainActor
    func testDeposits() async throws {
        let device = try FakeDevice(self)
        let (store, _) = await started(device)
        try await store.add(title: "Banque", payload: login())
        await locked(store)
        let key = try device.ring.current(with: FakeProtector()).forCore.autofill
        let reader = try AutofillReader.open(key: key, snapshot: XCTUnwrap(device.autofill.snapshot()), deposits: [])
        let request = SaveRequest(service: "mail.fr", username: "ada", password: "nouveau")
        let deposit = try XCTUnwrap(reader.save(request: request))
        try device.autofill.add(AutoFillDeposit(id: deposit.id, data: deposit.data))
        let damaged = AutoFillDeposit(id: UUID(), data: Data([1, 2, 3]))
        try device.autofill.add(damaged)

        _ = await store.unlock()
        let titles = try await store.items(active).map(\.title)
        XCTAssertEqual(titles, ["Banque", "mail.fr"])
        await eventually("dépôt effacé") { (try? device.autofill.depositIDs()) == [damaged.id] }
        await eventually("signalé") { store.unreadableDeposits == 1 }
        XCTAssertEqual(device.suggestions.identities.count, 2)
    }

    // MARK: Effacer

    @MainActor
    func testEraseEverything() async throws {
        let account = FakeAccount(), device = try FakeDevice(self, account: account)
        try device.installKeyForge1("vault-array.sealed.txt")
        let (store, _) = device.store()
        _ = await store.unlock()
        try await store.setSync(true)
        try await store.eraseEverything(includingCloud: true)
        XCTAssertEqual(store.phase, .closed)
        XCTAssertEqual(store.status?.state, .fresh(.none))
        for keychain in [device.own, device.shared, device.exchange, device.oldVault, device.oldKeys, account.items] {
            XCTAssertEqual(keychain.items, [:])
        }
        XCTAssertFalse(FileManager.default.fileExists(atPath: device.folder.url.path))
        let isOpen = await store.proceed(with: .start)
        XCTAssertTrue(isOpen)
        XCTAssertEqual(store.vaults.map(\.active), [0])
    }
}

private extension Payload {
    /// La date du mot de passe est tenue par le cœur.
    func dated(like other: Payload) -> Payload {
        guard case .login(var login) = self, case .login(let known) = other else { return self }
        login.passwordChangedAt = known.passwordChangedAt
        return .login(login)
    }
}
