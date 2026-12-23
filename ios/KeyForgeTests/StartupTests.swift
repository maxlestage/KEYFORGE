import XCTest
@testable import KeyForge

/// Les règles du démarrage, seules, puis chaque panne contre le vrai cœur. Une règle les domine : un
/// coffre qui ne s'ouvre pas n'est jamais remplacé par un coffre vide.
final class StartupTests: XCTestCase {
    // MARK: Règles

    func testStates() {
        func state(
            _ folder: VaultFolder.Status, _ keys: KeyRing.State, old: OldParts = [],
            progress: UpgradeProgress? = nil, cloud: CloudCopy = .none
        ) -> StartupState {
            Startup.state(StartupFacts(folder: folder, keys: keys, old: old, progress: progress, cloud: cloud))
        }
        // Installation neuve, clés d'une installation précédente ou création coupée comprises.
        for keys in [KeyRing.State.absent, .ready, .renewalInterrupted, .incomplete(missing: [.vault])] {
            XCTAssertEqual(state(.new, keys), .fresh(.none))
            XCTAssertEqual(state(.new, keys, cloud: .ready), .fresh(.ready))
            XCTAssertEqual(state(.new, keys, old: .cloud, cloud: .keyForge1), .fresh(.keyForge1))
            XCTAssertEqual(state(.new, keys, old: .vault), .upgrade(.vault))
            XCTAssertEqual(state(.new, keys, old: [.identity, .cloud]), .upgrade([.identity, .cloud]))
            // Une base disparue l'emporte sur tout le reste.
            XCTAssertEqual(state(.missing, keys, old: .local, cloud: .ready), .blocked(.databaseMissing))
        }
        XCTAssertEqual(state(.present, .absent), .blocked(.keysLost))
        XCTAssertEqual(state(.present, .incomplete(missing: [.identity])), .blocked(.keysLost))
        XCTAssertEqual(state(.present, .incomplete(missing: [.vault, .autofill])), .blocked(.keysLost))
        XCTAssertEqual(state(.present, .incomplete(missing: [.autofill])), .closed(.autofillKey))
        XCTAssertEqual(state(.present, .renewalInterrupted), .closed(.renewal))
        XCTAssertEqual(state(.present, .ready), .closed(nil))
        // La reprise : à finir, finie, ou acceptée sans une partie.
        XCTAssertEqual(state(.present, .ready, old: .vault), .closed(.upgrade(.vault)))
        XCTAssertEqual(
            state(.present, .ready, old: .vault, progress: UpgradeProgress(verifiedIn: UUID())), .closed(nil)
        )
        XCTAssertEqual(state(.present, .ready, old: .vault, progress: UpgradeProgress(skipped: .vault)), .closed(nil))
        XCTAssertEqual(
            state(.present, .ready, old: .vault, progress: UpgradeProgress(verifiedIn: UUID(), isRetired: true)),
            .closed(.upgrade(.vault))
        )
    }

    func testChoices() {
        let facts = StartupFacts(folder: .present, keys: .ready)
        var rich = facts
        (rich.old, rich.cloud) = (.local, .ready)
        let troubles: [StartupTrouble] = [
            .databaseMissing, .databaseDamaged, .databaseOlder, .databaseNewer, .keysLost, .wrongKeys,
            .keysRefused, .oldDataUnreadable([.vault, .cloud]), .unavailable,
        ]
        for trouble in troubles {
            for facts in [facts, rich] {
                let choices = Startup.choices(.blocked(trouble), facts)
                XCTAssertFalse(choices.contains(.start), "\(trouble)")
                XCTAssertTrue(choices.contains(.exportReport), "\(trouble)")
                XCTAssertEqual(Set(choices).count, choices.count)
                XCTAssertFalse(trouble.title.isEmpty || trouble.explanation.isEmpty)
                XCTAssertFalse(choices.contains { $0.label.isEmpty })
            }
        }
        // Rien ne remplace un coffre intact.
        for trouble in [StartupTrouble.databaseNewer, .oldDataUnreadable(.vault), .unavailable] {
            XCTAssertFalse(Startup.choices(.blocked(trouble), rich).contains(where: \.replacesVault))
        }
        XCTAssertEqual(
            Startup.choices(.blocked(.databaseMissing), facts), [.retry, .restoreBackup, .exportReport, .startOver]
        )
        XCTAssertEqual(
            Startup.choices(.blocked(.databaseMissing), rich),
            [.retry, .resumeFromCloud, .resumeFromKeyForge1, .restoreBackup, .exportReport]
        )
        XCTAssertEqual(
            Startup.choices(.blocked(.oldDataUnreadable([.vault, .cloud])), facts),
            [.retry, .continueWithout([.vault, .cloud]), .exportReport],
            "les écarter l'une après l'autre s'arrêterait encore"
        )
        XCTAssertEqual(Startup.choices(.fresh(.none), facts), [.start, .restoreBackup])
        XCTAssertEqual(Startup.choices(.fresh(.keyPending), facts), [.start, .restoreBackup])
        XCTAssertEqual(Startup.choices(.fresh(.keyForge1), facts), [.resumeFromCloud, .restoreBackup])
        XCTAssertEqual(Startup.choices(.closed(.renewal), facts), [.unlock])

        // Un coffre mis de côté est une issue de plus, quand celui-ci est perdu ; jamais une raison de moins
        // de réessayer.
        var kept = facts
        kept.hasAside = true
        XCTAssertEqual(
            Startup.choices(.blocked(.keysLost), kept), [.retry, .restoreBackup, .showAside, .exportReport, .startOver]
        )
        XCTAssertFalse(Startup.choices(.blocked(.unavailable), kept).contains(.showAside))
        // Un retour commencé se termine en ouvrant, quoi qu'il manque entre-temps.
        for folder in [VaultFolder.Status.missing, .present] {
            for keys in [KeyRing.State.absent, .incomplete(missing: [.identity]), .ready] {
                let facts = StartupFacts(folder: folder, keys: keys, isReturning: true)
                XCTAssertEqual(Startup.state(facts), .closed(.returning))
            }
        }
    }

    /// Aucun code du cœur ne mène à une création, sauf celle qui n'était pas allée à son terme.
    func testRemedies() {
        for code in ErrorCode.allCases {
            for keys in [KeyRing.State.ready, .renewalInterrupted] {
                let remedy = Startup.remedy(for: code, keys: keys, triedRenewed: false)
                XCTAssertEqual(remedy == .finishCreation, code == .notCreated, "\(code)")
                XCTAssertEqual(remedy == .tryRenewedKeys, code == .wrongKey && keys == .renewalInterrupted)
            }
        }
        XCTAssertEqual(Startup.remedy(for: .wrongKey, keys: .renewalInterrupted, triedRenewed: true), .stop(.wrongKeys))
        XCTAssertEqual(Startup.remedy(for: .missing, keys: .ready, triedRenewed: false), .stop(.databaseMissing))
        XCTAssertEqual(Startup.remedy(for: .corrupted, keys: .ready, triedRenewed: false), .stop(.databaseDamaged))
        XCTAssertEqual(Startup.remedy(for: .rollback, keys: .ready, triedRenewed: false), .stop(.databaseOlder))
        XCTAssertEqual(Startup.remedy(for: .newerVersion, keys: .ready, triedRenewed: false), .stop(.databaseNewer))
        XCTAssertEqual(Startup.remedy(for: .storageFull, keys: .ready, triedRenewed: false), .stop(.unavailable))
        XCTAssertEqual(Startup.trouble(for: KeyRingError.incomplete), .keysLost)
        XCTAssertEqual(Startup.trouble(for: VaultEnclaveError.refused), .keysRefused)
        XCTAssertEqual(Startup.trouble(for: MemoryKeychain.Failure()), .unavailable)
    }

    // MARK: Installation neuve

    func testNothingIsCreatedUnasked() throws {
        let device = try FakeDevice(self)
        let keeper = device.launch()
        XCTAssertEqual(keeper.status().state, .fresh(.none))
        XCTAssertEqual(keeper.status().choices, [.start, .restoreBackup])
        for request in [OpeningRequest.unlock, .acceptOlder, .replace, .skipping(.vault)] {
            XCTAssertThrowsError(try keeper.open(request, with: .none))
        }
        XCTAssertEqual(try device.folder.status(), .new)
        XCTAssertEqual(try device.ring.state(), .absent)
        XCTAssertEqual(keeper.status().state, .fresh(.none))
    }

    func testCreateThenReopen() throws {
        let device = try FakeDevice(self)
        var keeper = device.launch()
        try keeper.open(.create, with: .owner)
        try keeper.add("Banque")
        XCTAssertEqual(keeper.status().protection, .secureEnclave)
        keeper.close()
        XCTAssertFalse(keeper.isOpen)
        XCTAssertThrowsError(try keeper.titles()) { XCTAssertEqual(($0 as? KeyForgeError)?.code, .locked) }

        keeper = device.launch()
        let status = keeper.status()
        XCTAssertEqual(status.state, .closed(nil))
        XCTAssertTrue(status.needsAuthentication)
        // Sans authentification, rien ne s'ouvre et rien ne change.
        XCTAssertThrowsError(try keeper.open(.unlock, with: .none))
        // Créer à nouveau, ou remplacer un coffre sain, est refusé.
        for request in [OpeningRequest.create, .replace] {
            XCTAssertThrowsError(try device.launch().open(request, with: .owner))
        }
        try keeper.open(.unlock, with: .owner)
        XCTAssertEqual(try keeper.titles(), ["Banque"])
        // Les suggestions et l'instantané suivent.
        _ = keeper.settle()
        XCTAssertEqual(device.suggestions.identities.map(\.service), ["exemple.fr"])
        let reader = try AutofillReader.open(
            key: device.ring.current(with: FakeProtector()).forCore.autofill,
            snapshot: try XCTUnwrap(device.autofill.snapshot()), deposits: []
        )
        XCTAssertEqual(try reader.list(wanted: .password, services: ["exemple.fr"]).suggested.map(\.title), ["Banque"])
    }

    /// L'app est tuée après chaque geste de la création, du premier enregistrement et de la
    /// fermeture : le lancement suivant ouvre toujours, et n'a pas perdu ce qui était enregistré.
    func testCreationCutAnywhere() throws {
        let device = try FakeDevice(self)
        try device.launch().runOnce(.create, with: .owner)
        let total = device.cut.count
        XCTAssertGreaterThan(total, 20)
        for limit in 0...total {
            let device = try FakeDevice(self)
            var isSaved = false
            do {
                let keeper = device.launch(killedAfter: limit)
                try keeper.open(.create, with: .owner)
                try keeper.add("Banque")
                isSaved = true
                _ = keeper.settle()
                keeper.close()
            } catch {}
            let keeper = device.launch()
            switch keeper.status().state {
            case .fresh:
                XCTAssertFalse(isSaved, "coupé après \(limit) gestes")
                try keeper.open(.create, with: .owner)
            case .closed:
                try keeper.open(.unlock, with: .owner)
            case let state:
                XCTFail("coupé après \(limit) gestes : \(state)")
                continue
            }
            XCTAssertEqual(try keeper.titles(), isSaved ? ["Banque"] : [], "coupé après \(limit) gestes")
            _ = keeper.settle()
            keeper.close()
            try device.launch().runOnce(with: .owner)
        }
    }

    // MARK: Pannes

    /// Un appareil avec un coffre d'une entrée, fermé.
    private func installed() throws -> FakeDevice {
        let device = try FakeDevice(self)
        let keeper = device.launch()
        try keeper.open(.create, with: .owner)
        try keeper.add("Banque")
        _ = keeper.settle()
        keeper.close()
        return device
    }

    private func assertBlocked(
        _ device: FakeDevice, _ trouble: StartupTrouble, file: StaticString = #filePath, line: UInt = #line
    ) -> VaultKeeper {
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner), file: file, line: line) {
            XCTAssertEqual(($0 as? StartupError)?.trouble, trouble, file: file, line: line)
        }
        XCTAssertFalse(keeper.isOpen, file: file, line: line)
        XCTAssertEqual(keeper.status().state, .blocked(trouble), file: file, line: line)
        XCTAssertFalse(keeper.status().choices.isEmpty, file: file, line: line)
        XCTAssertFalse(keeper.diagnosis().contains("Banque"), file: file, line: line)
        return keeper
    }

    func testDatabaseGone() throws {
        let device = try installed()
        let copy = device.folder.url.appendingPathExtension("copie")
        try FileManager.default.moveItem(at: device.folder.database, to: copy)
        XCTAssertEqual(device.launch().status().state, .blocked(.databaseMissing))
        let keeper = assertBlocked(device, .databaseMissing)
        XCTAssertFalse(FileManager.default.fileExists(atPath: device.folder.database.path), "rien n'est recréé")
        XCTAssertThrowsError(try keeper.open(.create, with: .owner))

        // Retrouvée, elle s'ouvre.
        try FileManager.default.moveItem(at: copy, to: device.folder.database)
        try keeper.open(.unlock, with: .owner)
        XCTAssertEqual(try keeper.titles(), ["Banque"])
    }

    func testDamagedDatabaseIsSetAside() throws {
        let device = try installed()
        var bytes = try Data(contentsOf: device.folder.database)
        for index in stride(from: 4096, to: bytes.count, by: 64) { bytes[index] ^= 0xff }
        try bytes.write(to: device.folder.database)
        let keeper = assertBlocked(device, .databaseDamaged)
        XCTAssertEqual(try Data(contentsOf: device.folder.database), bytes, "la base n'a pas été touchée")

        // L'utilisateur accepte d'en ouvrir une autre : l'ancienne est gardée.
        try keeper.open(.replace, with: .owner)
        XCTAssertEqual(try keeper.titles(), [])
        try keeper.add("Mail")
        keeper.close()
        let aside = try XCTUnwrap(device.folder.aside().first)
        XCTAssertEqual(try Data(contentsOf: aside.appendingPathComponent(VaultFolder.databaseName)), bytes)
        XCTAssertTrue(keeper.status().hasAside)

        let next = device.launch()
        try next.open(.unlock, with: .owner)
        XCTAssertEqual(try next.titles(), ["Mail"])
        try next.eraseAside()
        XCTAssertEqual(try device.folder.aside(), [])
        XCTAssertEqual(try next.titles(), ["Mail"])
    }

    /// Remplacer un coffre illisible, coupé n'importe où : l'ancienne base est toujours quelque part.
    func testReplacementCutAnywhere() throws {
        func damaged() throws -> FakeDevice {
            let device = try installed()
            try Data(repeating: 7, count: 9000).write(to: device.folder.database)
            return device
        }
        let device = try damaged()
        XCTAssertThrowsError(try device.launch().open(.unlock, with: .owner))
        let before = device.cut.count
        let keeper = device.launch()
        _ = try? keeper.open(.unlock, with: .owner)
        try keeper.open(.replace, with: .owner)
        for limit in before...device.cut.count {
            for isKilled in [true, false] {
                let device = try damaged()
                let keys = try device.ring.current(with: FakeProtector())
                let keeper = isKilled ? device.launch(killedAfter: limit) : device.launch(failingAt: limit)
                _ = try? keeper.open(.unlock, with: .owner)
                _ = try? keeper.open(.replace, with: .owner)
                keeper.close()

                let next = device.launch()
                do { try next.open(.unlock, with: .owner) } catch { try next.open(.replace, with: .owner) }
                XCTAssertEqual(try next.titles(), [])
                let kept = try device.folder.aside().filter {
                    try Data(contentsOf: $0.appendingPathComponent(VaultFolder.databaseName)).count == 9000
                }
                XCTAssertEqual(kept.count, 1, "geste \(limit)")
                // Les clés se lisaient : elles sont gardées, avec ce qui est de côté.
                XCTAssertEqual(try device.ring.current(with: FakeProtector()), keys)
            }
        }
    }

    func testOlderDatabase() throws {
        let device = try installed()
        let old = try Data(contentsOf: device.folder.database)
        var keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        try keeper.add("Mail")
        keeper.close()
        try old.write(to: device.folder.database)

        keeper = assertBlocked(device, .databaseOlder)
        XCTAssertEqual(keeper.status().choices.first, .acceptOlder)
        try keeper.open(.acceptOlder, with: .owner)
        XCTAssertEqual(try keeper.titles(), ["Banque"])
        keeper.close()
        // Acceptée une fois, elle est la base connue.
        try device.launch().runOnce(with: .owner)
    }

    func testLostKeys() throws {
        let device = try installed()
        let saved = device.own.items
        device.own.items["vault"] = nil
        var keeper = assertBlocked(device, .keysLost)
        device.own.items = saved
        try keeper.open(.unlock, with: .owner)
        keeper.close()

        // Une enclave qui ne répond pas n'est pas une clé perdue.
        let refusal = OwnerGrant(protector: FakeProtector(chip: 1), wrapsKeys: true)
        XCTAssertThrowsError(try keeper.open(.unlock, with: refusal))
        XCTAssertEqual(keeper.status().state, .blocked(.keysRefused))
        try keeper.open(.unlock, with: .owner)
        keeper.close()
        // Remplacé quand même, à la demande : ces clés sont gardées avec l'ancien coffre.
        let other = try installed()
        let refused = other.own.items
        keeper = other.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: refusal))
        try keeper.open(.replace, with: refusal)
        XCTAssertTrue(["vault", "identity"].allSatisfy { other.own.items.values.contains(refused[$0]!) })
        try keeper.eraseAside()
        // L'ancienne clé de remplissage sert aux dépôts en retard ; elle n'ouvre pas de coffre.
        XCTAssertEqual(Set(other.own.items.keys), ["vault", "identity", "generation", KeyRing.previousAutofillAccount])
        XCTAssertEqual(try other.folder.aside(), [])
        keeper.close()

        // Des clés d'un autre coffre.
        for role in ["vault", "identity"] {
            device.own.items[role] = Data([2]) + (try FakeProtector().wrap(randomBytes(32)))
        }
        keeper = assertBlocked(device, .wrongKeys)

        // Toutes perdues : un autre coffre n'est ouvert qu'à la demande.
        device.own.items = [:]
        device.shared.items = [:]
        keeper = assertBlocked(device, .keysLost)
        try keeper.open(.replace, with: .owner)
        XCTAssertEqual(try keeper.titles(), [])
        XCTAssertEqual(try device.folder.aside().count, 1)
    }

    /// La clé de remplissage n'ouvre pas le coffre : perdue, elle se remplace.
    func testLostAutofillKey() throws {
        let device = try installed()
        device.shared.items["autofill"] = nil
        let keeper = device.launch()
        XCTAssertEqual(keeper.status().state, .closed(.autofillKey))
        try keeper.open(.unlock, with: .owner)
        XCTAssertEqual(try keeper.titles(), ["Banque"])
        _ = keeper.settle()
        let key = try device.ring.current(with: FakeProtector()).forCore.autofill
        XCTAssertNoThrow(
            try AutofillReader.open(key: key, snapshot: XCTUnwrap(device.autofill.snapshot()), deposits: [])
        )
    }

    /// Un trousseau qui ne répond pas n'est ni un coffre absent, ni des clés perdues.
    func testSilentKeychain() throws {
        let device = try installed()
        device.own.readsFail = true
        let keeper = device.launch()
        XCTAssertEqual(keeper.status().state, .blocked(.unavailable))
        XCTAssertThrowsError(try keeper.open(.replace, with: .owner))
        XCTAssertThrowsError(try keeper.open(.create, with: .owner))
        device.own.readsFail = false
        XCTAssertEqual(try device.folder.aside(), [])
        try keeper.open(.unlock, with: .owner)
        XCTAssertEqual(try keeper.titles(), ["Banque"])
    }

    // MARK: Renouvellement

    /// Ce que ferait l'extension : ouvrir l'instantané avec l'une des clés du trousseau, y ajouter ses
    /// dépôts, et enregistrer un identifiant de plus.
    private func extensionSaves(on device: FakeDevice, knowing site: String) throws {
        let snapshot = try XCTUnwrap(device.autofill.snapshot())
        let deposits = try device.autofill.deposits().map { Deposit(id: $0.id, data: $0.data) }
        let keys = try KeyRing.autofillKeys(in: device.shared, with: FakeProtector())
        let reader = try XCTUnwrap(
            keys.lazy.compactMap {
                try? AutofillReader.open(key: SecretBytes(Data($0)), snapshot: snapshot, deposits: deposits)
            }.first, "l'extension n'ouvre plus l'instantané"
        )
        XCTAssertEqual(try reader.list(wanted: .password, services: [site]).suggested.count, 1)
        let request = SaveRequest(service: "forum.fr", username: "ada", password: "autre")
        let deposit = try XCTUnwrap(reader.save(request: request))
        try device.autofill.add(AutoFillDeposit(id: deposit.id, data: deposit.data))
    }

    /// Le renouvellement des clés, coupé après chaque geste, avec un dépôt de l'extension scellé sous
    /// l'ancienne clé : le coffre s'ouvre, le dépôt est versé, l'extension lit l'instantané.
    func testRenewalCutAnywhere() throws {
        func ready() throws -> FakeDevice {
            let device = try installed()
            let reader = try AutofillReader.open(
                key: device.ring.current(with: FakeProtector()).forCore.autofill,
                snapshot: XCTUnwrap(device.autofill.snapshot()), deposits: []
            )
            let request = SaveRequest(service: "mail.fr", username: "ada", password: "nouveau")
            let deposit = try XCTUnwrap(reader.save(request: request))
            try device.autofill.add(AutoFillDeposit(id: deposit.id, data: deposit.data))
            return device
        }
        let device = try ready()
        var keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        let before = device.cut.count
        try keeper.renewKeys(with: FakeProtector())
        let total = device.cut.count
        XCTAssertGreaterThan(total - before, 30)
        for limit in before...total {
            let device = try ready()
            let old = try device.ring.current(with: FakeProtector())
            keeper = device.launch(killedAfter: limit)
            try keeper.open(.unlock, with: .owner)
            try? keeper.renewKeys(with: FakeProtector())

            // Avant même que l'app ne revienne, l'extension lit l'instantané, retrouve ce qu'elle a
            // enregistré, et enregistre encore.
            device.cut.launch()
            try extensionSaves(on: device, knowing: "mail.fr")
            keeper = device.launch()
            try keeper.open(.unlock, with: .owner)
            _ = keeper.settle()
            let context = "coupé après \(limit) gestes"
            XCTAssertEqual(try keeper.titles(), ["Banque", "forum.fr", "mail.fr"], context)
            XCTAssertEqual(keeper.refusedDeposits, [], context)
            XCTAssertEqual(try device.autofill.depositIDs(), [], context)
            XCTAssertEqual(try device.ring.state(), .ready, context)
            let keys = try device.ring.current(with: FakeProtector())
            if limit == total { XCTAssertNotEqual(keys, old) }
            XCTAssertNoThrow(
                try AutofillReader.open(
                    key: keys.forCore.autofill, snapshot: XCTUnwrap(device.autofill.snapshot()), deposits: []
                ), context
            )
            keeper.close()
            try device.launch().runOnce(with: .owner)
        }
    }
}
