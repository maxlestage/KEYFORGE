import XCTest
@testable import KeyForge

/// La reprise de KeyForge 1, depuis les coffres écrits par son vrai code (`vectors/legacy`), coupée
/// à chaque geste. À tout instant, l'ancien coffre est intact ou le nouveau a tout.
final class UpgradeTests: XCTestCase {
    // MARK: Une reprise entière

    func testEverythingIsKept() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-v2.sealed.txt", wrapped: true)
        try device.installIdentity()
        device.defaults.set(60, forKey: "settings.clipboardExpiry")
        device.defaults.set(false, forKey: "settings.haptics")
        device.defaults.set("gibberish", forKey: "settings.defaultMode")
        device.defaults.set(Data(#"{"length":9}"#.utf8), forKey: "generator.pinOptions")

        var keeper = device.launch()
        XCTAssertEqual(keeper.status().state, .upgrade([.vault, .identity]))
        XCTAssertTrue(keeper.status().needsAuthentication)
        let report = try XCTUnwrap(keeper.open(.unlock, with: .owner).upgrade)
        XCTAssertTrue(report.verified && report.settings && report.identity != nil)
        XCTAssertEqual(report.created, try Vectors.expected("vault-v2").count)
        try Vectors.check("vault-v2", in: keeper)
        try keeper.use(.none) { session in
            XCTAssertEqual(try session.policy().clipboardClear, 60)
            XCTAssertEqual(try session.preference(preference: .haptics), "false")
            XCTAssertEqual(try session.preference(preference: .generatorMode), "gibberish")
            XCTAssertEqual(try session.preference(preference: .pinOptions), #"{"length":9}"#)
        }
        _ = keeper.settle()
        // Rien n'est effacé pendant ce lancement, même coffre rouvert.
        keeper.close()
        try keeper.open(.unlock, with: .owner)
        _ = keeper.settle()
        keeper.close()
        XCTAssertEqual(try oldParts(device), .local)
        XCTAssertEqual(keeper.status().sync.mode, .off)
        XCTAssertEqual(device.account.items.items, [:], "rien ne part dans iCloud sans qu'on l'ait demandé")

        // Un autre lancement rouvre le nouveau coffre : l'ancien s'en va, clé comprise.
        keeper = device.launch()
        XCTAssertEqual(keeper.status().state, .closed(nil))
        XCTAssertNil(try keeper.open(.unlock, with: .owner).upgrade)
        XCTAssertEqual(try oldParts(device), .local)
        _ = keeper.settle()
        XCTAssertEqual(try oldParts(device), [])
        XCTAssertEqual(device.oldKeys.items, [:])
        try Vectors.check("vault-v2", in: keeper)
        keeper.close()
        try device.launch().runOnce(with: .owner)
    }

    private func oldParts(_ device: FakeDevice) throws -> OldParts {
        try device.services().old.parts()
    }

    /// Les autres formes du coffre de KeyForge 1.
    func testOtherVaults() throws {
        for (name, file, sealed) in [
            ("vault-array", "vault-array.plain.json", false), ("vault-array", "vault-array.sealed.txt", true),
            ("vault-50", "vault-50.sealed.txt", true),
        ] {
            let device = try FakeDevice(self)
            try device.installKeyForge1(file, sealed: sealed)
            let keeper = device.launch()
            XCTAssertFalse(keeper.status().needsAuthentication, file)
            XCTAssertEqual(try keeper.open(.unlock, with: .none).upgrade?.verified, true, file)
            try Vectors.check(name, in: keeper)
            XCTAssertEqual(keeper.status().protection, .keychain)
        }
    }

    /// Une identité sans coffre, ou des réglages seuls.
    func testPartialSources() throws {
        var device = try FakeDevice(self)
        try device.installIdentity()
        XCTAssertEqual(device.launch().status().state, .upgrade(.identity))
        XCTAssertNotNil(try device.launch().open(.unlock, with: .none).upgrade?.identity)

        device = try FakeDevice(self)
        device.defaults.set(0, forKey: "settings.clipboardExpiry")
        let keeper = device.launch()
        XCTAssertEqual(keeper.status().state, .fresh(.none))
        XCTAssertNil(try keeper.open(.create, with: .none).upgrade, "rien à raconter")
        let longest = privacySettings().first { $0.setting == .clipboardClear }?.maxSeconds
        XCTAssertEqual(try keeper.use(.none) { try $0.policy().clipboardClear }, longest)
    }

    /// Ce que l'utilisateur fait entre la reprise et l'effacement n'empêche pas l'un ni l'autre.
    func testEditsBeforeRetirement() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-50.sealed.txt")
        let ids = try Vectors.expected("vault-50").map(\.id)
        let keeper = device.launch()
        try keeper.open(.unlock, with: .none)
        try keeper.use(.entries) { session in
            _ = try session.trash(ids: [ids[0], ids[1]])
            _ = try session.purge(ids: [ids[1]])
            _ = try session.setFavorite(ids: [ids[2]], favorite: true)
            _ = try session.setArchived(ids: [ids[3]], archived: true)
            var item = try session.item(id: ids[4])
            item.payload = .login(Login(username: "x", password: "changé"))
            _ = try session.saveItem(item: item)
            let other = try session.createVault(details: VaultDetails(name: "Travail"))
            _ = try session.moveItems(ids: [ids[5]], vault: other)
        }
        keeper.close()
        try device.launch().runOnce()
        XCTAssertEqual(try oldParts(device), [])
        let last = device.launch()
        try last.open(.unlock, with: .none)
        try last.use(.none) { session in
            XCTAssertNotNil(try session.itemSummary(id: ids[0]).trashedAt)
            XCTAssertThrowsError(try session.item(id: ids[1]))
            XCTAssertEqual(try session.password(ids[4]), "changé")
        }
    }

    // MARK: Pannes

    /// Une seule lecture en échec arrête tout, avant la moindre écriture.
    func testOneFailedReadStopsEverything() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-array.sealed.txt")
        try device.installIdentity()
        try device.installKeyForge1Cloud("merge-cloud.sealed.txt")
        for source in [device.oldVault, device.oldKeys, device.oldIdentity, device.account.oldVault, device.account.oldKey] {
            source.readsFail = true
            let keeper = device.launch()
            XCTAssertThrowsError(try keeper.open(.unlock, with: .none))
            XCTAssertEqual(keeper.status().state == .upgrade([.vault, .identity, .cloud]), false)
            source.readsFail = false
            XCTAssertEqual(try device.folder.status(), .new)
            XCTAssertEqual(try device.ring.state(), .absent)
        }
        let keeper = device.launch()
        try keeper.open(.unlock, with: .none)
        try Vectors.check("vault-array", in: keeper)
    }

    /// Un ancien coffre illisible n'est ni compté comme vide, ni effacé, ni oublié.
    func testUnreadableVault() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-v2.sealed.txt", key: randomBytes(32))
        try device.installIdentity()
        let before = device.oldVault.items
        for _ in 0..<2 {
            let keeper = device.launch()
            XCTAssertThrowsError(try keeper.open(.unlock, with: .none)) {
                XCTAssertEqual(($0 as? StartupError)?.trouble, .oldDataUnreadable(.vault), "l'identité se lit : elle n'est pas en cause")
            }
            XCTAssertFalse(keeper.isOpen)
            XCTAssertEqual(keeper.status().state, .blocked(.oldDataUnreadable(.vault)))
            XCTAssertEqual(keeper.status().choices, [.retry, .continueWithout(.vault), .exportReport])
            XCTAssertThrowsError(try keeper.open(.replace, with: .none), "rien à remplacer")
        }
        // L'utilisateur accepte de continuer sans : l'ancien coffre reste, à jamais.
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .none))
        try keeper.open(.skipping(.vault), with: .none)
        XCTAssertEqual(try keeper.titles(), [])
        try keeper.add("Mail")
        keeper.close()
        for _ in 0..<2 { try device.launch().runOnce() }
        XCTAssertEqual(device.oldVault.items, before)
        XCTAssertEqual(device.oldKeys.items.count, 1)
        XCTAssertEqual(device.oldIdentity.items, [:], "l'identité, elle, a été reprise et vérifiée")
        let last = device.launch()
        XCTAssertEqual(last.status().state, .closed(nil))
        try last.open(.unlock, with: .none)
        XCTAssertEqual(try last.titles(), ["Mail"])
    }

    /// La Secure Enclave ne rend pas l'ancienne clé : on réessaie, ou on continue sans.
    func testOldKeyRefused() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-array.sealed.txt", wrapped: true)
        let keeper = device.launch()
        let refusal = OwnerGrant(protector: FakeProtector(chip: 1), wrapsKeys: true)
        XCTAssertThrowsError(try keeper.open(.unlock, with: refusal))
        XCTAssertEqual(keeper.status().state, .blocked(.oldDataUnreadable(.vault)))
        XCTAssertEqual(try device.folder.status(), .new)
        try keeper.open(.unlock, with: .owner)
        try Vectors.check("vault-array", in: keeper)
    }

    /// La base neuve disparaît avant que l'ancien coffre ne soit effacé : il se reprend à nouveau.
    func testResumeFromKeyForge1AfterLoss() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-50.sealed.txt")
        try device.launch().runOnce()
        try FileManager.default.removeItem(at: device.folder.url)
        let keeper = device.launch()
        XCTAssertEqual(keeper.status().state, .blocked(.databaseMissing))
        XCTAssertTrue(keeper.status().choices.contains(.resumeFromKeyForge1))
        try keeper.open(.replace, with: .none)
        try Vectors.check("vault-50", in: keeper)
        XCTAssertEqual(try oldParts(device), .vault)
    }

    // MARK: Coupures

    /// Un appareil sous KeyForge 1. `isSynced` : il partageait aussi ce coffre par iCloud.
    private func old(isSynced: Bool) throws -> FakeDevice {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-array.sealed.txt", wrapped: true)
        try device.installIdentity()
        if isSynced { try device.installKeyForge1Cloud("vault-array.sealed.txt", key: "vaultKeyHex") }
        return device
    }

    /// Deux lancements (reprise, puis réouverture qui efface l'ancien coffre), dérangés à chaque
    /// geste sur le trousseau, le disque ou le cœur, puis relancés.
    private func disturb(
        isSynced: Bool, _ how: String, _ launch: (FakeDevice, Int) -> VaultKeeper
    ) throws {
        let device = try old(isSynced: isSynced)
        var totals: [Int] = []
        for _ in 0..<2 {
            try device.launch().runOnce(with: .owner)
            totals.append(device.cut.count)
        }
        device.cut.launch()
        XCTAssertEqual(try oldParts(device), isSynced ? .cloud : [])
        XCTAssertGreaterThan(totals.min() ?? 0, 30)

        for (stage, total) in totals.enumerated() {
            for position in 0...total {
                let context = "lancement \(stage), \(how) au geste \(position)"
                let device = try old(isSynced: isSynced)
                for _ in 0..<stage { try device.launch().runOnce(with: .owner) }
                try? launch(device, position).runOnce(with: .owner)

                // L'ancien coffre est entier, ou le nouveau a tout, sans lui.
                device.cut.launch()
                let isIntact = try oldParts(device).contains(.vault) && !device.oldKeys.items.isEmpty
                if stage == 0 { XCTAssertTrue(isIntact, context) }
                if !isIntact {
                    let left = (device.oldVault.items, device.oldKeys.items, device.account.oldVault.items)
                    device.oldVault.items = [:]
                    device.oldKeys.items = [:]
                    device.account.oldVault.items = [:]
                    let keeper = device.launch()
                    try keeper.open(.unlock, with: .owner)
                    try Vectors.check("vault-array", in: keeper)
                    keeper.close()
                    (device.oldVault.items, device.oldKeys.items, device.account.oldVault.items) = left
                }
                for _ in 0..<3 {
                    let keeper = device.launch()
                    try keeper.open(.unlock, with: .owner)
                    try Vectors.check("vault-array", in: keeper)
                    XCTAssertEqual(try keeper.titles().count, 3, context)
                    XCTAssertEqual(try keeper.use(.none) { try $0.identities().count }, 1, context)
                    _ = keeper.settle()
                    XCTAssertEqual(keeper.status().sync.mode, isSynced ? .on : .off, context)
                    XCTAssertNil(keeper.status().sync.problem, context)
                    keeper.close()
                }
                XCTAssertTrue(try oldParts(device).isDisjoint(with: .local), context)
                XCTAssertEqual(device.oldKeys.items, [:], context)
                // Un autre appareil du compte retrouve tout.
                guard isSynced, position.isMultiple(of: 7) else { continue }
                let other = try FakeDevice(self, account: device.account).launch()
                try other.open(.create, with: .owner)
                _ = other.settle()
                try Vectors.check("vault-array", in: other)
            }
        }
    }

    func testUpgradeCutAnywhere() throws {
        try disturb(isSynced: false, "coupé") { $0.launch(killedAfter: $1) }
    }

    func testSyncedUpgradeCutAnywhere() throws {
        try disturb(isSynced: true, "coupé") { $0.launch(killedAfter: $1) }
    }

    /// Un seul geste échoue, et l'app continue : jamais une erreur prise pour une absence.
    func testOneFailureAnywhere() throws {
        for isSynced in [false, true] {
            try disturb(isSynced: isSynced, "un échec") { $0.launch(failingAt: $1) }
        }
    }

    /// KeyForge 1 réinstallé un moment, après la reprise : ce qu'il a enregistré est repris aussi.
    func testKeyForge1CameBack() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-array.sealed.txt")
        for _ in 0..<2 { try device.launch().runOnce() }
        XCTAssertEqual(try oldParts(device), [])
        try device.installKeyForge1("vault-50.sealed.txt")
        let keeper = device.launch()
        XCTAssertEqual(keeper.status().state, .closed(.upgrade(.vault)))
        XCTAssertEqual(try keeper.open(.unlock, with: .none).upgrade?.verified, true)
        try Vectors.check("vault-array", in: keeper)
        try Vectors.check("vault-50", in: keeper)
        keeper.close()
        try device.launch().runOnce()
        XCTAssertEqual(try oldParts(device), [])
    }

    // MARK: iCloud

    /// Qui synchronisait garde la synchronisation, sans rien faire, et deux appareils mis à jour
    /// chacun de leur côté se retrouvent.
    func testSyncedAccountStaysSynced() throws {
        let account = FakeAccount()
        let phone = try FakeDevice(self, account: account), tablet = try FakeDevice(self, account: account)
        try phone.installKeyForge1("vault-50.sealed.txt")
        try tablet.installKeyForge1("merge-cloud.sealed.txt", key: try Vectors.key("cloudKeyHex"))
        try phone.installKeyForge1Cloud("merge-cloud.sealed.txt")
        let old = (account.oldVault.items, account.oldKey.items)

        var titles: [String] = []
        for device in [phone, tablet, phone] {
            let keeper = device.launch()
            try keeper.open(.unlock, with: .owner)
            _ = keeper.settle()
            XCTAssertEqual(keeper.status().sync.mode, .on)
            XCTAssertNil(keeper.status().sync.problem)
            XCTAssertNil(keeper.status().sync.oldCopyProblem)
            try Vectors.check("vault-50", in: keeper)
            titles = try keeper.titles()
            XCTAssertEqual(try keeper.use(.none) { try $0.isSyncing() }, true)
            // La clé du coffre reste dans la Secure Enclave, même synchronisé.
            XCTAssertEqual(keeper.status().protection, .secureEnclave)
            keeper.close()
        }
        XCTAssertGreaterThan(titles.count, 100)
        XCTAssertFalse(account.items.items.isEmpty)
        XCTAssertEqual(account.oldVault.items, old.0, "l'ancienne copie d'iCloud n'est jamais touchée")
        XCTAssertEqual(account.oldKey.items, old.1)

        // Un changement voyage.
        let writer = phone.launch()
        try writer.open(.unlock, with: .owner)
        let id = try writer.add("Banque")
        writer.close()
        var reader = tablet.launch()
        try reader.open(.unlock, with: .owner)
        XCTAssertTrue(reader.settle().entries)
        XCTAssertEqual(try reader.use(.none) { try $0.password(id) }, "secret")
        // L'ancien coffre local de chacun est parti ; pas celui d'iCloud.
        XCTAssertTrue(try oldParts(tablet) == .cloud && oldParts(phone) == .cloud)

        // Un seul bouton l'efface, et tout reste là.
        XCTAssertTrue(reader.status().sync.hasOldCopy)
        try reader.eraseOldCopy(evenUnread: false)
        XCTAssertFalse(reader.status().sync.hasOldCopy)
        reader.close()
        reader = phone.launch()
        try reader.open(.unlock, with: .owner)
        XCTAssertEqual(try reader.titles(), (titles + ["Banque"]).sorted())
    }

    /// Les deux coffres de KeyForge 1 sont réunis comme il le faisait lui-même.
    func testBothVaultsAreMerged() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("merge-local.sealed.txt")
        try device.installKeyForge1Cloud("merge-cloud.sealed.txt")
        let keeper = device.launch()
        let report = try XCTUnwrap(keeper.open(.unlock, with: .none).upgrade)
        XCTAssertTrue(report.verified && report.readLocal > 0 && report.readCloud > 0)
        try Vectors.check("merge", in: keeper)
        XCTAssertEqual(try keeper.titles().count, try Vectors.expected("merge").count)
    }

    /// Les éléments d'iCloud arrivent avant leur clé : dérivée de celle de KeyForge 1, c'est la même.
    func testItemsArriveBeforeTheirKey() throws {
        let account = FakeAccount()
        let phone = try FakeDevice(self, account: account), tablet = try FakeDevice(self, account: account)
        try phone.installKeyForge1Cloud("vault-array.sealed.txt", key: "vaultKeyHex")
        try phone.launch().runOnce(.create)
        let key = account.key.items
        XCTAssertEqual(key.count, 1)
        account.key.items = [:]
        try tablet.launch().runOnce(.create)
        XCTAssertEqual(account.key.items, key)
        XCTAssertEqual(tablet.launch().status().sync.mode, .on)
    }

    /// Un iPhone neuf d'un compte resté à KeyForge 1.
    func testNewDeviceFromKeyForge1Cloud() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1Cloud("merge-cloud.sealed.txt")
        let keeper = device.launch()
        XCTAssertEqual(keeper.status().state, .fresh(.keyForge1))
        XCTAssertEqual(keeper.status().choices.first, .resumeFromCloud)
        try keeper.open(.create, with: .owner)
        XCTAssertGreaterThan(try keeper.titles().count, 50)
        _ = keeper.settle()
        XCTAssertEqual(keeper.status().sync.mode, .on)
    }

    /// Les réglages que KeyForge 1 partageait, plus récents que ceux de l'appareil.
    func testSharedSettings() throws {
        struct Snapshot: Encodable {
            var changedAt: Date
            var values: [String: Data]
        }
        func plist(_ value: Any) throws -> Data {
            try PropertyListSerialization.data(fromPropertyList: value, format: .binary, options: 0)
        }
        for (offset, expected) in [(60.0, "false"), (-60.0, "true")] {
            let device = try FakeDevice(self)
            try device.installKeyForge1Cloud("merge-cloud.sealed.txt")
            device.defaults.set(true, forKey: "settings.haptics")
            device.defaults.set(Date(), forKey: "settings.changedAt")
            device.account.oldSettings.items["icloud"] = try JSONEncoder().encode(
                Snapshot(changedAt: Date().addingTimeInterval(offset), values: ["settings.haptics": plist(false)])
            )
            let keeper = device.launch()
            try keeper.open(.create, with: .none)
            XCTAssertEqual(try keeper.use(.none) { try $0.preference(preference: .haptics) }, expected)
        }
    }
}
