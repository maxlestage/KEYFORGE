import XCTest
@testable import KeyForge

/// Les façons de perdre des données trouvées en relecture, une par test : ce qui s'efface a d'abord
/// été relu ailleurs, et ce qui ne s'ouvre plus aujourd'hui garde de quoi s'ouvrir un jour.
final class NoLossTests: XCTestCase {
    /// Un appareil avec un coffre d'une entrée, fermé.
    private func installed(account: FakeAccount? = nil) throws -> FakeDevice {
        let device = try FakeDevice(self, account: account)
        let keeper = device.launch()
        try keeper.open(.create, with: .owner)
        try keeper.add("Banque")
        _ = keeper.settle()
        keeper.close()
        return device
    }

    private func damage(_ device: FakeDevice) throws {
        try Data(repeating: 7, count: 9000).write(to: device.folder.database)
    }

    /// Les clés mises de côté, sous chaque nom.
    private func keysAside(_ device: FakeDevice) throws -> [[UInt8]] {
        try device.own.items.filter { $0.key.contains(".aside-") }
            .map { try FakeProtector().unwrap(Data($0.value.dropFirst())) }
    }

    // MARK: Un coffre mis de côté

    /// Une base plus ancienne, mise de côté, est saine : renouveler ensuite les clés du nouveau coffre
    /// ne la rend pas illisible.
    func testRenewalKeepsTheKeysOfTheVaultSetAside() throws {
        let device = try installed()
        let old = try Data(contentsOf: device.folder.database)
        let keys = try device.ring.current(with: FakeProtector())
        var keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        try keeper.add("Mail")
        keeper.close()
        try old.write(to: device.folder.database)
        keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        try keeper.open(.replace, with: .owner)
        _ = keeper.settle()
        try keeper.renewKeys(with: FakeProtector())
        keeper.close()

        let kept = try keysAside(device)
        XCTAssertTrue(kept.contains(keys.vault) && kept.contains(keys.identity))
        let aside = try XCTUnwrap(device.folder.aside().first)
        let session = try KeyForgeSession.open(directory: aside, keys: keys.forCore, expectedGeneration: nil)
        XCTAssertEqual(try session.titles(), ["Banque"])
        _ = try session.lock()
        try keeper.eraseAside()
        XCTAssertEqual(try keysAside(device), [])
    }

    /// La base avait adopté les clés neuves quand l'app a été tuée, et l'enclave ne répond plus : les
    /// clés neuves, seules bonnes, sont mises de côté elles aussi.
    func testInterruptedRenewalSetsAsideBothSeries() throws {
        let device = try installed()
        let new = try device.ring.prepareRenewal(with: FakeProtector())
        let session = try KeyForgeSession.open(
            directory: device.folder.url,
            keys: device.ring.current(with: FakeProtector()).forCore, expectedGeneration: nil
        )
        try session.rotateKeys(keys: new.forCore)
        _ = try session.lock()

        let keeper = device.launch(), refusal = OwnerGrant(protector: FakeProtector(chip: 1), wrapsKeys: true)
        XCTAssertThrowsError(try keeper.open(.unlock, with: refusal))
        try keeper.open(.replace, with: refusal)
        keeper.close()
        let kept = try keysAside(device)
        XCTAssertTrue(kept.contains(new.vault) && kept.contains(new.identity))
    }

    /// Base abîmée : l'instantané du remplissage automatique est la dernière copie lisible des mots de
    /// passe. Le coffre neuf ne l'écrase pas.
    func testLastReadableCopyIsKept() throws {
        let device = try installed()
        let snapshot = try XCTUnwrap(device.autofill.snapshot())
        try damage(device)
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        try keeper.open(.replace, with: .owner)
        _ = keeper.settle()
        XCTAssertNotEqual(try device.autofill.snapshot(), snapshot)
        XCTAssertTrue(device.exchange.items.values.contains(snapshot))
        XCTAssertTrue(keeper.status().hasAside)
        try keeper.eraseAside()
        XCTAssertFalse(device.exchange.items.values.contains(snapshot))
        XCTAssertFalse(keeper.status().hasAside)
    }

    /// Une panne passagère (enclave muette, iPhone verrouillé) a fait proposer de remplacer le coffre.
    /// S'il s'ouvre au moment de le faire, il s'ouvre, et rien n'est mis de côté.
    func testHealthyVaultIsNotReplacedAfterAPassingFailure() throws {
        let device = try installed()
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: OwnerGrant(protector: FakeProtector(chip: 1), wrapsKeys: true)))
        XCTAssertEqual(keeper.status().state, .blocked(.keysRefused))
        try keeper.open(.replace, with: .owner)
        XCTAssertEqual(try keeper.titles(), ["Banque"])
        XCTAssertEqual(try device.folder.aside(), [])
        keeper.close()

        // Une panne passagère pendant l'essai arrête tout, sans rien remplacer.
        XCTAssertThrowsError(try keeper.open(.unlock, with: OwnerGrant(protector: FakeProtector(chip: 1), wrapsKeys: true)))
        device.own.readsFail = true
        XCTAssertThrowsError(try keeper.open(.replace, with: .owner))
        device.own.readsFail = false
        XCTAssertEqual(try device.folder.aside(), [])
        try device.launch().runOnce(with: .owner)
    }

    /// Une clé abîmée a une issue : le coffre peut se reprendre ailleurs, et rien n'est perdu.
    func testDamagedKeyLeavesAWayOut() throws {
        let device = try installed()
        device.own.items["vault"] = Data([9, 9, 9])
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        XCTAssertEqual(keeper.status().state, .blocked(.keysLost))
        try keeper.open(.replace, with: .owner)
        XCTAssertTrue(device.own.items.contains { $0.key.contains(".aside-") && $0.value == Data([9, 9, 9]) })
        XCTAssertEqual(try device.folder.aside().count, 1)
    }

    /// Un numéro de génération abîmé n'est pas une clé perdue.
    func testDamagedGenerationStillOpens() throws {
        let device = try installed()
        device.own.items[KeyRing.generationAccount] = Data([1])
        let keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        XCTAssertEqual(try keeper.titles(), ["Banque"])
        XCTAssertNotNil(try device.ring.generation())
    }

    // MARK: Revenir à un coffre mis de côté

    /// Un appareil dont le coffre, « Banque », a été mis de côté pour un coffre neuf, « Mail ». Fermé.
    /// `newKeys` : le coffre neuf a ses propres clés.
    private func replaced(newKeys: Bool = false) throws -> FakeDevice {
        let device = try installed()
        let healthy = try Data(contentsOf: device.folder.database)
        try damage(device)
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        try keeper.open(.replace, with: .owner)
        try keeper.add("Mail")
        _ = keeper.settle()
        if newKeys { try keeper.renewKeys(with: FakeProtector()) }
        keeper.close()
        // La panne était passagère : le fichier de côté se lit de nouveau.
        let aside = try XCTUnwrap(device.folder.aside().first)
        try healthy.write(to: aside.appendingPathComponent(VaultFolder.databaseName))
        return device
    }

    /// Chaque base de cet appareil, en place ou de côté, et les titres qu'une série de clés du trousseau
    /// permet d'y lire. Rien de ce que l'app note n'est cru.
    private func everything(on device: FakeDevice) throws -> [[String]] {
        let wrapped = device.own.items.filter { $0.key.hasPrefix("vault") || $0.key.hasPrefix("identity") }
        func keys(_ prefix: String) throws -> [[UInt8]] {
            try wrapped.filter { $0.key.hasPrefix(prefix) }.map { try FakeProtector().unwrap(Data($0.value.dropFirst())) }
        }
        let vaults = try Set(keys("vault")), identities = try Set(keys("identity"))
        let folders = try ([device.folder.url] + device.folder.aside()).filter {
            FileManager.default.fileExists(atPath: $0.appendingPathComponent(VaultFolder.databaseName).path)
        }
        return try folders.map { folder in
            for vault in vaults {
                for identity in identities where identity != vault {
                    let copy = folder.deletingLastPathComponent().appendingPathComponent("essai-" + UUID().uuidString)
                    try FileManager.default.createDirectory(at: copy, withIntermediateDirectories: true)
                    defer { try? FileManager.default.removeItem(at: copy) }
                    try FileManager.default.copyItem(
                        at: folder.appendingPathComponent(VaultFolder.databaseName),
                        to: copy.appendingPathComponent(VaultFolder.databaseName)
                    )
                    let keys = KeyRing.Keys(vault: vault, identity: identity, autofill: randomBytes(32))
                    if let session = try? KeyForgeSession.open(directory: copy, keys: keys.forCore, expectedGeneration: nil) {
                        defer { _ = try? session.lock() }
                        return try session.titles()
                    }
                }
            }
            XCTFail("aucune clé n'ouvre \(folder.lastPathComponent)")
            return []
        }.sorted { $0.joined() < $1.joined() }
    }

    /// Regarder dans un coffre mis de côté ne change rien, ni à lui, ni à celui qui est en place.
    func testLookingInsideChangesNothing() throws {
        for newKeys in [false, true] {
            let device = try replaced(newKeys: newKeys)
            let keeper = device.launch()
            try keeper.open(.unlock, with: .owner)
            _ = keeper.settle()
            let vault = try XCTUnwrap(keeper.asideVaults().first)
            XCTAssertTrue(vault.hasDatabase && !vault.wasReadable && vault.size > 0)
            XCTAssertNotNil(vault.setAsideAt)
            let database = device.folder.aside(vault.id).appendingPathComponent(VaultFolder.databaseName)
            let before = try Data(contentsOf: database), keys = device.own.items
            let contents = try keeper.asideContents(vault.id, with: .owner)
            XCTAssertEqual(contents.items.map(\.title), ["Banque"])
            XCTAssertEqual(contents.vaults.count, 1)
            XCTAssertEqual(try Data(contentsOf: database), before)
            XCTAssertEqual(device.own.items, keys)
            XCTAssertEqual(try keeper.titles(), ["Mail"])
            // Aucune copie ne traîne.
            let names = try FileManager.default.contentsOfDirectory(atPath: database.deletingLastPathComponent().deletingLastPathComponent().path)
            XCTAssertFalse(names.contains { $0.contains(".apercu-") }, "\(names)")
        }
    }

    /// Revenir, puis revenir encore : à chaque fois l'autre coffre est mis de côté, et rien ne manque.
    func testReturningBothWays() throws {
        for newKeys in [false, true] {
            let device = try replaced(newKeys: newKeys)
            var keeper = device.launch()
            try keeper.open(.unlock, with: .owner)
            _ = keeper.settle()
            for expected in [["Banque"], ["Mail"], ["Banque"]] {
                let vaults = try keeper.asideVaults()
                XCTAssertEqual(vaults.count, 1)
                try keeper.checkAside(vaults[0].id, with: .owner)
                try keeper.open(.returnTo(vaults[0].id), with: .owner)
                _ = keeper.settle()
                XCTAssertEqual(try keeper.titles(), expected)
                XCTAssertEqual(try keeper.asideVaults().map(\.wasReadable), [true])
                XCTAssertEqual(try device.folder.asideIDs().count, 1)
                // L'extension suit le coffre en place.
                let reader = try reader(device)
                XCTAssertEqual(try reader.list(wanted: .password, services: ["exemple.fr"]).suggested.map(\.title), expected)
                keeper.close()
                XCTAssertEqual(try everything(on: device), [["Banque"], ["Mail"]])
                // Le lancement suivant ne voit qu'un coffre ordinaire.
                keeper = device.launch()
                XCTAssertEqual(keeper.status().state, .closed(nil))
                try keeper.open(.unlock, with: .owner)
                XCTAssertEqual(try keeper.titles(), expected)
            }
            // Une vieille base remise en place se voit encore.
            XCTAssertNotNil(try device.ring.generation())
        }
    }

    /// Le retour, coupé après chaque geste ou gêné par une panne : les deux coffres sont toujours là avec
    /// leurs clés, et l'ouverture suivante mène à l'un ou à l'autre.
    func testReturnCutAnywhere() throws {
        func ready(_ newKeys: Bool) throws -> (FakeDevice, UUID) {
            let device = try replaced(newKeys: newKeys)
            return (device, try XCTUnwrap(device.folder.asideIDs().first))
        }
        for (newKeys, isKilled) in [(false, true), (true, true), (true, false)] {
            let (device, id) = try ready(newKeys)
            let keeper = device.launch()
            try keeper.checkAside(id, with: .owner)
            let before = device.cut.count
            try keeper.open(.returnTo(id), with: .owner)
            _ = keeper.settle()
            keeper.close()
            for limit in before...device.cut.count {
                let (device, id) = try ready(newKeys)
                let keeper = isKilled ? device.launch(killedAfter: limit) : device.launch(failingAt: limit)
                try? keeper.checkAside(id, with: .owner)
                _ = try? keeper.open(.returnTo(id), with: .owner)
                _ = keeper.settle()
                keeper.close()
                let place = "geste \(limit), \(isKilled ? "tuée" : "en panne")"
                XCTAssertEqual(try everything(on: device), [["Banque"], ["Mail"]], place)

                let next = device.launch()
                if case .blocked = next.status().state { XCTFail("\(place) : \(next.status().state)") }
                try next.open(.unlock, with: .owner)
                _ = next.settle()
                let titles = try next.titles()
                XCTAssertTrue(titles == ["Banque"] || titles == ["Mail"], place)
                let vaults = try next.asideVaults()
                XCTAssertEqual(vaults.filter(\.hasDatabase).count, 1, place)
                let other = try next.asideContents(XCTUnwrap(vaults.first { $0.hasDatabase }).id, with: .owner)
                XCTAssertEqual(Set(other.items.map(\.title) + titles), ["Banque", "Mail"], place)
                next.close()
                XCTAssertEqual(device.launch().status().state, .closed(nil), place)
            }
        }
    }

    /// Un coffre qui ne s'ouvre toujours pas : le dire, et ne rien déplacer.
    func testReturningToAnUnreadableVaultChangesNothing() throws {
        let device = try installed()
        try damage(device)
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        try keeper.open(.replace, with: .owner)
        try keeper.add("Mail")
        let id = try XCTUnwrap(device.folder.asideIDs().first)
        for look in [{ try keeper.checkAside(id, with: .owner) }, { _ = try keeper.asideContents(id, with: .owner) }] {
            XCTAssertThrowsError(try look()) { XCTAssertEqual(($0 as? StartupError)?.trouble, .databaseDamaged) }
        }
        // Une enclave qui ne répond pas n'est pas une clé perdue.
        XCTAssertThrowsError(try keeper.checkAside(id, with: OwnerGrant(protector: FakeProtector(chip: 1)))) {
            XCTAssertEqual(($0 as? StartupError)?.trouble, .keysRefused)
        }
        XCTAssertEqual(try keeper.titles(), ["Mail"])
        XCTAssertEqual(try device.folder.asideIDs(), [id])
        XCTAssertFalse(keeper.status().state == .closed(.returning))
    }

    /// Effacer un coffre mis de côté ne prend pas les clés d'un autre, même quand les deux ont les mêmes.
    func testErasingOneKeepsTheOthers() throws {
        let device = try replaced()
        let keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        let bank = try XCTUnwrap(keeper.asideVaults().first).id
        try keeper.open(.returnTo(bank), with: .owner)
        _ = keeper.settle()
        let mail = try XCTUnwrap(keeper.asideVaults().first).id
        keeper.close()
        try damage(device)
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        try keeper.open(.replace, with: .owner)
        try keeper.renewKeys(with: FakeProtector())
        let broken = try XCTUnwrap(keeper.asideVaults().first { $0.id != mail }).id

        try keeper.eraseAside(broken)
        XCTAssertEqual(try keeper.asideVaults().map(\.id), [mail])
        XCTAssertEqual(try keeper.asideContents(mail, with: .owner).items.map(\.title), ["Mail"])
        try keeper.eraseAside(mail)
        XCTAssertEqual(try keeper.asideVaults(), [])
        XCTAssertFalse(keeper.status().hasAside)
        XCTAssertFalse(device.own.items.keys.contains { $0.contains(".aside-") })
        XCTAssertEqual(try keeper.titles(), [])
    }

    /// Tant qu'aucun autre coffre n'est en place, celui de côté est peut-être le seul : il ne s'efface pas.
    func testTheOnlyVaultLeftIsNotErased() throws {
        let device = try replaced()
        let keeper = device.launch()
        let id = try XCTUnwrap(keeper.asideVaults().first).id
        try FileManager.default.removeItem(at: device.folder.url)
        XCTAssertThrowsError(try keeper.eraseAside(id))
        // Il reste une issue : y revenir.
        XCTAssertTrue(keeper.status().choices.contains(.showAside))
        try keeper.checkAside(id, with: .owner)
        try keeper.open(.returnTo(id), with: .owner)
        XCTAssertEqual(try keeper.titles(), ["Banque"])
    }

    private func note(_ device: FakeDevice) -> URL {
        device.folder.url.deletingLastPathComponent().appendingPathComponent("KeyForge.return")
    }

    /// Un appareil dont le retour à « Banque » a été coupé juste après avoir été noté : rien n'a bougé.
    private func returnJustNoted() throws -> (FakeDevice, UUID) {
        for limit in 0..<200 {
            let device = try replaced(newKeys: true)
            let id = try XCTUnwrap(device.folder.asideIDs().first)
            let keeper = device.launch(killedAfter: limit)
            _ = try? keeper.open(.returnTo(id), with: .owner)
            keeper.close()
            if FileManager.default.fileExists(atPath: note(device).path) {
                device.cut.launch()
                XCTAssertEqual(try device.folder.asideIDs(), [id])
                XCTAssertEqual(try device.folder.status(), .present)
                return (device, id)
            }
        }
        throw XCTSkip("jamais noté")
    }

    /// Le retour a commencé, et l'autre coffre ne s'ouvre plus. Celui qui est en place n'a pas bougé : il
    /// s'ouvre, au lieu de rester hors d'atteinte ou d'être remplacé.
    func testAReturnThatCannotFinishGivesTheVaultBack() throws {
        for insists in [false, true] {
            let (device, id) = try returnJustNoted()
            let database = device.folder.aside(id).appendingPathComponent(VaultFolder.databaseName)
            try Data(repeating: 7, count: 9000).write(to: database)
            let keeper = device.launch()
            if insists {
                XCTAssertThrowsError(try keeper.open(.returnTo(id), with: .owner)) {
                    XCTAssertEqual(($0 as? StartupError)?.trouble, .databaseDamaged)
                }
                // Repartir d'une sauvegarde, comme l'écran le propose alors : le coffre sain est retrouvé.
                try keeper.open(.replace, with: .owner)
            } else {
                try keeper.open(.unlock, with: .owner)
            }
            XCTAssertEqual(try keeper.titles(), ["Mail"])
            XCTAssertEqual(try device.folder.asideIDs(), [id])
            XCTAssertEqual(keeper.status().state, .closed(nil))
        }
    }

    /// La note du retour ne se lit pas à l'instant (iPhone verrouillé) : elle n'est pas jetée pour autant.
    func testAnUnreadableReturnIsNotForgotten() throws {
        let (device, _) = try returnJustNoted()
        let note = note(device)
        try FileManager.default.removeItem(at: note)
        // Un dossier : le nom est là, sa lecture échoue.
        try FileManager.default.createDirectory(at: note, withIntermediateDirectories: false)
        let keeper = device.launch()
        XCTAssertEqual(keeper.status().state, .blocked(.unavailable))
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        XCTAssertTrue(FileManager.default.fileExists(atPath: note.path))
    }

    /// Coupé, coupé encore pendant que l'ouverture le terminait : les deux coffres sont là, avec leurs clés.
    func testReturnCutTwice() throws {
        for first in stride(from: 20, to: 110, by: 9) {
            for second in stride(from: 1, to: 120, by: 13) {
                let device = try replaced(newKeys: true)
                let id = try XCTUnwrap(device.folder.asideIDs().first)
                var keeper = device.launch(killedAfter: first)
                _ = try? keeper.open(.returnTo(id), with: .owner)
                keeper.close()
                keeper = device.launch(killedAfter: second)
                _ = try? keeper.open(.unlock, with: .owner)
                _ = keeper.settle()
                keeper.close()
                let place = "gestes \(first) et \(second)"
                XCTAssertEqual(try everything(on: device), [["Banque"], ["Mail"]], place)
                keeper = device.launch()
                try keeper.open(.unlock, with: .owner)
                let vaults = try keeper.asideVaults()
                XCTAssertEqual(vaults.map(\.hasDatabase), [true], place)
                let other = try keeper.asideContents(vaults[0].id, with: .owner)
                XCTAssertEqual(Set(other.items.map(\.title) + (try keeper.titles())), ["Banque", "Mail"], place)
            }
        }
    }

    /// Un retour coupé, puis un autre coffre choisi : chacun des trois garde ses clés sous son nom, aucun ne
    /// passe pour disparu, et effacer l'un ne coûte pas l'autre.
    func testChangingOnesMindDuringAReturn() throws {
        for (turn, limit) in stride(from: 20, to: 170, by: 5).enumerated() {
            var wanted = ["Mail", "Banque", "Notes"][turn % 3]
            let device = try replaced(newKeys: true)
            let bank = try XCTUnwrap(device.folder.asideIDs().first)
            var keeper = device.launch()
            try keeper.open(.unlock, with: .owner)
            keeper.close()
            let healthy = try Data(contentsOf: device.folder.database)
            try damage(device)
            XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
            try keeper.open(.replace, with: .owner)
            try keeper.add("Notes")
            _ = keeper.settle()
            try keeper.renewKeys(with: FakeProtector())
            keeper.close()
            let mail = try XCTUnwrap(device.folder.asideIDs().first { $0 != bank })
            try healthy.write(to: device.folder.aside(mail).appendingPathComponent(VaultFolder.databaseName))

            keeper = device.launch(killedAfter: limit)
            _ = try? keeper.open(.returnTo(bank), with: .owner)
            _ = keeper.settle()
            keeper.close()

            let place = "geste \(limit), puis \(wanted)"
            keeper = device.launch()
            func find(_ title: String) throws -> UUID? {
                try keeper.asideVaults().first {
                    try $0.hasDatabase && keeper.asideContents($0.id, with: .owner).items.map(\.title) == [title]
                }?.id
            }
            if let id = try find(wanted) {
                try keeper.checkAside(id, with: .owner)
                try keeper.open(.returnTo(id), with: .owner)
            } else {
                try keeper.open(.unlock, with: .owner)
                // Il était en place : le retour noté se termine quand même.
                if try keeper.titles() != [wanted] { wanted = "Banque" }
            }
            _ = keeper.settle()
            XCTAssertEqual(try keeper.titles(), [wanted], place)
            XCTAssertEqual(try everything(on: device), [["Banque"], ["Mail"], ["Notes"]], place)
            let vaults = try keeper.asideVaults()
            XCTAssertEqual(vaults.map(\.hasDatabase), [true, true], place)
            let left = ["Mail", "Banque", "Notes"].filter { $0 != wanted }
            try keeper.eraseAside(XCTUnwrap(find(left[0])))
            let last = try XCTUnwrap(keeper.asideVaults().first)
            XCTAssertEqual(try keeper.asideContents(last.id, with: .owner).items.map(\.title), [left[1]], place)
            XCTAssertTrue(try device.ring.asideIDs().contains(last.id), place)
        }
    }

    /// Un compte synchronisé : revenir à un coffre qui n'a pas suivi ne retire rien, ni de lui, ni d'iCloud.
    func testReturningWithICloudLosesNothing() throws {
        let account = FakeAccount(), device = try installed(account: account)
        var keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        try keeper.enableSync()
        _ = keeper.settle()
        keeper.close()
        let healthy = try Data(contentsOf: device.folder.database)
        try damage(device)
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        try keeper.open(.replace, with: .owner)
        _ = keeper.settle()
        XCTAssertEqual(try keeper.titles(), ["Banque"])
        try keeper.add("Mail")
        keeper.close()
        let id = try XCTUnwrap(device.folder.asideIDs().first)
        try healthy.write(to: device.folder.aside(id).appendingPathComponent(VaultFolder.databaseName))
        for _ in 0..<3 {
            let id = try XCTUnwrap(device.folder.asideIDs().first)
            keeper = device.launch()
            try keeper.checkAside(id, with: .owner)
            try keeper.open(.returnTo(id), with: .owner)
            _ = keeper.settle()
            XCTAssertEqual(try keeper.titles(), ["Banque", "Mail"])
            keeper.close()
        }
        let other = try FakeDevice(self, account: account).launch()
        try other.open(.create, with: .owner)
        _ = other.settle()
        XCTAssertEqual(try other.titles(), ["Banque", "Mail"])
    }

    /// Le coffre en place est en panne : celui de côté est peut-être le seul à s'ouvrir, il ne s'efface pas.
    func testNothingIsErasedWhileTheVaultIsBroken() throws {
        let device = try replaced()
        let id = try XCTUnwrap(device.folder.asideIDs().first)
        try damage(device)
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        XCTAssertThrowsError(try keeper.eraseAside(id))
        XCTAssertEqual(try device.folder.asideIDs(), [id])
    }

    /// Verrouillage biométrique activé après coup : les clés d'un coffre mis de côté avant rejoignent aussi
    /// la Secure Enclave. Coupé n'importe où, ce coffre s'ouvre encore.
    func testKeysSetAsideJoinTheEnclave() throws {
        func ready() throws -> (FakeDevice, UUID) {
            let device = try FakeDevice(self), keeper = device.launch()
            try keeper.open(.create, with: .none)
            try keeper.add("Banque")
            keeper.close()
            let healthy = try Data(contentsOf: device.folder.database)
            try damage(device)
            XCTAssertThrowsError(try keeper.open(.unlock, with: .none))
            try keeper.open(.replace, with: .none)
            keeper.close()
            let id = try XCTUnwrap(device.folder.asideIDs().first)
            try healthy.write(to: device.folder.aside(id).appendingPathComponent(VaultFolder.databaseName))
            return (device, id)
        }
        func forms(_ device: FakeDevice) -> Set<UInt8?> {
            Set(device.own.items.filter { $0.key.contains(".aside-") }.map(\.value.first))
        }
        for opens in [true, false] {
            let (device, id) = try ready()
            XCTAssertEqual(forms(device), [1])
            let keeper = device.launch()
            if opens {
                try keeper.open(.unlock, with: .owner)
                XCTAssertNil(keeper.settle().protectionProblem)
            } else {
                try keeper.setProtection(true, with: .owner)
            }
            XCTAssertEqual(forms(device), [2])
            XCTAssertEqual(try keeper.asideContents(id, with: .owner).items.map(\.title), ["Banque"])
        }
        let (counted, _) = try ready()
        try counted.launch().setProtection(true, with: .owner)
        for limit in 0..<counted.cut.count {
            let (device, id) = try ready()
            try? device.launch(killedAfter: limit).setProtection(true, with: .owner)
            XCTAssertEqual(try device.launch().asideContents(id, with: .owner).items.map(\.title), ["Banque"], "geste \(limit)")
        }
    }

    /// Tout effacer, coupé n'importe où : tant qu'il reste de quoi lire un mot de passe, l'app ne se dit pas
    /// neuve, et l'utilisateur sait qu'il faut recommencer.
    func testErasingEverythingIsNeverHalfDoneInSilence() throws {
        let whole = try replaced()
        try whole.launch().eraseEverything(includingCloud: false)
        for limit in 0..<whole.cut.count {
            let device = try replaced()
            try? device.launch(killedAfter: limit).eraseEverything(includingCloud: false)
            guard case .fresh = device.launch().status().state else { continue }
            XCTAssertEqual(try device.folder.asideIDs(), [], "geste \(limit)")
            XCTAssertFalse(device.own.items.keys.contains { $0.contains(".aside-") }, "geste \(limit)")
            XCTAssertEqual(device.exchange.items, [:], "geste \(limit)")
        }
    }

    // MARK: Extension et app ensemble

    private func reader(_ device: FakeDevice) throws -> AutofillReader {
        try AutofillReader.open(
            key: device.ring.current(with: FakeProtector()).forCore.autofill,
            snapshot: XCTUnwrap(device.autofill.snapshot()), deposits: []
        )
    }

    private func save(_ site: String, with reader: AutofillReader, on device: FakeDevice) throws {
        let deposit = try XCTUnwrap(reader.save(request: SaveRequest(service: site, username: "ada", password: "neuf")))
        try device.autofill.add(AutoFillDeposit(id: deposit.id, data: deposit.data))
    }

    /// L'extension, ouverte avant un renouvellement des clés, enregistre après : le site a déjà le
    /// nouveau mot de passe, le coffre doit l'avoir aussi.
    func testDepositSealedBeforeARenewal() throws {
        for relaunches in [false, true] {
            let device = try installed()
            var keeper = device.launch()
            try keeper.open(.unlock, with: .owner)
            _ = keeper.settle()
            let reader = try reader(device)
            try keeper.renewKeys(with: FakeProtector())
            if relaunches {
                keeper.close()
                keeper = device.launch()
            }
            try save("mail.fr", with: reader, on: device)
            if relaunches { try keeper.open(.unlock, with: .owner) }
            try keeper.republishAutofill()
            XCTAssertEqual(try keeper.titles(), ["Banque", "mail.fr"])
            XCTAssertEqual(keeper.refusedDeposits, [])
            XCTAssertEqual(try device.autofill.depositIDs(), [])
            keeper.close()
        }
    }

    /// L'extension lit et enregistre à n'importe quel moment d'un renouvellement des clés, avec ce
    /// qu'elle a lu alors ou un peu avant : rien de ce qu'elle a rangé n'est perdu.
    func testExtensionDuringARenewal() throws {
        var total = 0
        for delay in [0, 1, 4, 15] {
            var position = 0
            repeat {
                let device = try installed()
                let keeper = device.launch()
                try keeper.open(.unlock, with: .owner)
                _ = keeper.settle()
                var calls = 0, isInside = false, reader: AutofillReader?, saved = 0
                device.fuse.beforeCall = {
                    guard !isInside else { return }
                    isInside = true
                    defer { isInside = false; calls += 1 }
                    if calls == position { reader = try self.extensionReader(device) }
                    if calls == position + delay, let reader {
                        try self.save("mail.fr", with: reader, on: device)
                        saved += 1
                    }
                }
                try keeper.renewKeys(with: FakeProtector())
                total = calls
                device.fuse.beforeCall = nil
                let context = "lue au geste \(position), enregistrée \(delay) plus tard"
                if let reader, saved == 0 { try save("mail.fr", with: reader, on: device) }
                try keeper.republishAutofill()
                XCTAssertEqual(try keeper.titles(), reader == nil ? ["Banque"] : ["Banque", "mail.fr"], context)
                XCTAssertEqual(try device.autofill.depositIDs(), [], context)
                XCTAssertNoThrow(try extensionReader(device), context)
                keeper.close()
                position += 1
            } while position < total
        }
        XCTAssertGreaterThan(total, 30)
    }

    /// Ce que fait l'extension : les dépôts, l'instantané, puis l'une des clés du trousseau.
    private func extensionReader(_ device: FakeDevice) throws -> AutofillReader {
        let deposits = try device.autofill.deposits().map { Deposit(id: $0.id, data: $0.data) }
        let snapshot = try XCTUnwrap(device.autofill.snapshot())
        let keys = try KeyRing.autofillKeys(in: device.shared, with: FakeProtector())
        return try XCTUnwrap(keys.lazy.compactMap {
            try? AutofillReader.open(key: SecretBytes(Data($0)), snapshot: snapshot, deposits: deposits)
        }.first, "l'extension n'ouvre plus l'instantané")
    }

    /// La clé du coffre est perdue, celle du remplissage est là : ce que l'extension a enregistré
    /// entre dans le coffre qui le remplace.
    func testDepositsOutliveLostKeys() throws {
        let device = try installed()
        try save("mail.fr", with: reader(device), on: device)
        device.own.items["vault"] = nil
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        try keeper.open(.replace, with: .owner)
        _ = keeper.settle()
        XCTAssertEqual(try keeper.titles(), ["mail.fr"])
        XCTAssertEqual(try device.autofill.depositIDs(), [])
    }

    // MARK: KeyForge 1

    /// KeyForge 1 a été tué en rejoignant iCloud : son coffre était déjà sous la clé commune, celle de
    /// l'appareil encore l'ancienne. L'écarter d'iCloud ne le rend pas illisible.
    func testInterruptedJoinOfKeyForge1() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-array.sealed.txt", key: randomBytes(32))
        device.account.oldKey.items["icloud"] = Data(try Vectors.key("vaultKeyHex"))
        device.account.oldVault.items["icloud"] = Data("[[BROCOLIS:v4:abîmé]]".utf8)
        var keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .none))
        try keeper.open(.skipping(.cloud), with: .none)
        try Vectors.check("vault-array", in: keeper)
        keeper.close()
        // Et l'ancien coffre s'efface, une fois relu.
        keeper = device.launch()
        try keeper.open(.unlock, with: .none)
        _ = keeper.settle()
        XCTAssertEqual(device.oldVault.items, [:])
        try Vectors.check("vault-array", in: keeper)
    }

    /// Écarté pendant une panne passagère, l'ancien coffre se reprend plus tard.
    @MainActor
    func testSkippedVaultCanBeResumed() async throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-array.sealed.txt")
        let key = device.oldKeys.items
        device.oldKeys.items["brocolis"] = Data(randomBytes(32))
        let (store, _) = device.store()
        _ = await store.unlock()
        let isOpen = await store.proceed(with: .continueWithout(.vault))
        XCTAssertTrue(isOpen)
        await eventually("écarté") { store.status?.leftBehind == .vault }
        do {
            try await store.resumeKeyForge1()
            XCTFail("repris sans se lire")
        } catch { XCTAssertEqual((error as? StartupError)?.trouble, .oldDataUnreadable(.vault)) }
        XCTAssertEqual(store.status?.leftBehind, .vault)
        XCTAssertEqual(store.vaults.map(\.active), [0])

        device.oldKeys.items = key
        try await store.resumeKeyForge1()
        XCTAssertEqual(store.status?.leftBehind, [])
        XCTAssertEqual(store.upgradeReport?.verified, true)
        XCTAssertEqual(store.vaults.map(\.active), [3])
        store.lock()
        await store.refresh()
        XCTAssertFalse(device.oldVault.items.isEmpty, "gardé jusqu'à un autre lancement")
        let next = device.launch()
        try next.open(.unlock, with: .owner)
        _ = next.settle()
        XCTAssertTrue(device.oldVault.items.isEmpty)
        try Vectors.check("vault-array", in: next)
    }

    /// La base a disparu, et la Secure Enclave ne rend pas la clé de KeyForge 1 : l'utilisateur peut quand
    /// même repartir, et l'ancien coffre reste.
    func testReplacingWithUnreadableKeyForge1() throws {
        let device = try installed()
        try device.installKeyForge1("vault-array.sealed.txt")
        device.oldKeys.items = ["enclave": try FakeProtector(chip: 1).wrap(try Vectors.key("vaultKeyHex"))]
        try FileManager.default.removeItem(at: device.folder.url)
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .owner))
        XCTAssertThrowsError(try keeper.open(.replace, with: .owner)) {
            XCTAssertEqual(($0 as? StartupError)?.trouble, .oldDataUnreadable(.vault))
        }
        try keeper.open(.skipping(.vault), with: .owner)
        try keeper.add("Mail")
        keeper.close()
        for _ in 0..<2 { try device.launch().runOnce(with: .owner) }
        XCTAssertFalse(device.oldVault.items.isEmpty || device.oldKeys.items.isEmpty)
    }

    /// Deux parties illisibles : les écarter l'une après l'autre finit par ouvrir, sans écarter celle
    /// qui se lit.
    func testTwoUnreadableParts() throws {
        for order in [[OldParts.vault, .cloud], [.vault, .identity, .cloud]] {
            let device = try FakeDevice(self)
            try device.installKeyForge1("vault-array.sealed.txt", key: randomBytes(32))
            try device.installKeyForge1Cloud("merge-cloud.sealed.txt")
            device.account.oldKey.items["icloud"] = Data(randomBytes(32))
            try device.installIdentity()
            let keeper = device.launch()
            XCTAssertThrowsError(try keeper.open(.unlock, with: .none))
            for part in order.dropLast() { XCTAssertThrowsError(try keeper.open(.skipping(part), with: .none)) }
            try keeper.open(.skipping(order.last!), with: .none)
            XCTAssertEqual(try keeper.use(.none) { try $0.identities().count }, 1)
            keeper.close()
            for _ in 0..<2 { try device.launch().runOnce() }
            XCTAssertNotNil(device.oldVault.items["vault"], "ce qui n'a pas été repris reste")
            XCTAssertNotNil(device.account.oldVault.items["icloud"])
            XCTAssertNil(device.oldIdentity.items["device"])
        }
    }

    /// Les deux parties illisibles sont nommées ensemble, sans celle qui se lit : un seul choix suffit.
    func testUnreadablePartsAreAllNamed() throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-array.sealed.txt", key: randomBytes(32))
        try device.installKeyForge1Cloud("merge-cloud.sealed.txt")
        device.account.oldKey.items["icloud"] = Data(randomBytes(32))
        try device.installIdentity()
        let keeper = device.launch()
        XCTAssertThrowsError(try keeper.open(.unlock, with: .none)) {
            XCTAssertEqual(($0 as? StartupError)?.trouble, .oldDataUnreadable([.vault, .cloud]))
        }
        let choice = keeper.status().choices.first { if case .continueWithout = $0 { true } else { false } }
        XCTAssertEqual(choice, .continueWithout([.vault, .cloud]))
        try keeper.open(.skipping([.vault, .cloud]), with: .none)
        XCTAssertEqual(try keeper.use(.none) { try $0.identities().count }, 1)
        XCTAssertNotNil(device.oldVault.items["vault"])
    }

    /// La clé d'iCloud est arrivée, pas encore son coffre : l'effacer maintenant le rendrait illisible
    /// à son arrivée.
    func testOldCloudCopyStillArriving() throws {
        let device = try installed()
        device.account.oldKey.items["icloud"] = Data(try Vectors.key("cloudKeyHex"))
        let keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        XCTAssertThrowsError(try keeper.eraseOldCopy(evenUnread: false)) {
            XCTAssertEqual(($0 as? StartupError)?.trouble, .oldDataUnreadable(.cloud))
        }
        XCTAssertNotNil(device.account.oldKey.items["icloud"])
        try keeper.eraseOldCopy(evenUnread: true)
        XCTAssertNil(device.account.oldKey.items["icloud"])
    }

    // MARK: Couper la synchronisation

    /// Un autre appareil a publié une entrée, puis a disparu. Couper d'ici la reçoit avant d'effacer.
    func testDisablingSyncReadsTheAccountFirst() throws {
        let account = FakeAccount()
        let phone = try installed(account: account), tablet = try FakeDevice(self, account: account)
        let keeper = phone.launch()
        try keeper.open(.unlock, with: .owner)
        try keeper.enableSync()
        _ = keeper.settle()
        let other = tablet.launch()
        try other.open(.create, with: .owner)
        _ = other.settle()
        try other.add("Mail")
        other.close()

        try keeper.disableSync(erasingOldCopy: false)
        XCTAssertEqual(try keeper.titles(), ["Banque", "Mail"])
        XCTAssertTrue(account.items.items.isEmpty && account.key.items.isEmpty)
        XCTAssertEqual(keeper.status().sync.mode, .off)
    }

    /// Ce qu'iCloud contient ne se lit pas ici : rien n'est effacé sans un accord de plus.
    func testDisablingSyncKeepsWhatItCannotRead() throws {
        let account = FakeAccount()
        let device = try installed(account: account)
        let keeper = device.launch()
        try keeper.open(.unlock, with: .owner)
        try keeper.enableSync()
        _ = keeper.settle()
        let key = account.key.items

        func assertKept(_ what: String, line: UInt = #line) throws {
            let before = (account.items.items, account.key.items, account.oldVault.items)
            XCTAssertThrowsError(try keeper.disableSync(erasingOldCopy: true), what, line: line) {
                guard case .unread = $0 as? CloudSyncError else { return XCTFail("\(what) : \($0)", line: line) }
            }
            XCTAssertTrue((account.items.items, account.key.items, account.oldVault.items) == before, what, line: line)
        }
        account.items.items["futur"] = Data([99]) + Data(count: 1100)
        try assertKept("élément d'une version plus récente")
        account.items.items["futur"] = nil
        account.key.items = [:]
        try assertKept("éléments sans leur clé")
        account.key.items = key.mapValues { _ in Data([1]) }
        try assertKept("clé abîmée")
        account.key.items = key
        account.oldVault.items["icloud"] = Data("[[BROCOLIS:v4:abîmé]]".utf8)
        account.oldKey.items["icloud"] = Data(randomBytes(32))
        try assertKept("ancienne copie illisible")

        // Une panne n'est pas un contenu illisible : elle se réessaie.
        account.items.readsFail = true
        XCTAssertThrowsError(try keeper.disableSync(erasingOldCopy: false)) { XCTAssertFalse($0 is CloudSyncError) }
        account.items.readsFail = false
        XCTAssertFalse(account.key.items.isEmpty)

        try keeper.disableSync(erasingOldCopy: true, evenUnread: true)
        for keychain in [account.items, account.key, account.oldVault, account.oldKey] {
            XCTAssertEqual(keychain.items, [:])
        }
        XCTAssertEqual(try keeper.titles(), ["Banque"])
    }

    /// La même, coupée ou en panne à chaque geste : ce que l'appareil disparu avait publié est ici, ou
    /// encore dans iCloud.
    func testDisablingSyncCutAnywhere() throws {
        func ready() throws -> (FakeDevice, VaultKeeper) {
            let fuse = MemoryKeychain.Fuse(), account = FakeAccount(fuse: fuse)
            let phone = try installed(account: account)
            try phone.launch().runOnce(with: .owner)
            var keeper = phone.launch()
            try keeper.open(.unlock, with: .owner)
            try keeper.enableSync()
            _ = keeper.settle()
            keeper.close()
            let other = try FakeDevice(self, account: account).launch()
            try other.open(.create, with: .owner)
            _ = other.settle()
            try other.add("Mail")
            other.close()
            fuse.beforeCall = { try phone.cut.tick() }
            keeper = phone.launch()
            try keeper.open(.unlock, with: .owner)
            return (phone, keeper)
        }
        let (device, keeper) = try ready()
        let before = device.cut.count
        try keeper.disableSync(erasingOldCopy: true)
        let total = device.cut.count - before
        XCTAssertGreaterThan(total, 10)
        for position in 0..<total {
            for isKilled in [true, false] {
                let (device, keeper) = try ready()
                if isKilled {
                    device.cut.launch(killedAfter: position)
                } else {
                    device.cut.launch(failingAt: position)
                }
                try? keeper.disableSync(erasingOldCopy: true)
                keeper.close()
                let next = device.launch()
                try next.open(.unlock, with: .owner)
                _ = next.settle()
                XCTAssertEqual(try next.titles(), ["Banque", "Mail"], "geste \(position)")
                next.close()
            }
        }
    }

    /// Couper en effaçant l'ancienne copie reprend d'abord ce qu'un appareil resté à KeyForge 1 vient
    /// d'y écrire.
    func testDisablingSyncReadsTheOldCopyFirst() throws {
        for isOn in [true, false] {
            let device = try installed()
            let keeper = device.launch()
            try keeper.open(.unlock, with: .owner)
            if isOn { try keeper.enableSync() }
            _ = keeper.settle()
            try device.installKeyForge1Cloud("vault-array.sealed.txt", key: "vaultKeyHex")
            try keeper.disableSync(erasingOldCopy: true)
            XCTAssertTrue(device.account.oldVault.items.isEmpty && device.account.oldKey.items.isEmpty)
            try Vectors.check("vault-array", in: keeper)
        }
    }

    // MARK: Disque plein

    #if os(Linux)
    /// Le disque refuse d'agrandir un fichier au-delà d'une taille, quelle qu'elle soit : la reprise de
    /// KeyForge 1 échoue sans rien perdre, et aboutit une fois la place revenue.
    func testDiskFullDuringTheUpgrade() throws {
        signal(SIGXFSZ, SIG_IGN)
        var saved = rlimit()
        getrlimit(__rlimit_resource_t(RLIMIT_FSIZE.rawValue), &saved)
        defer { setrlimit(__rlimit_resource_t(RLIMIT_FSIZE.rawValue), &saved) }
        func limited<T>(_ size: UInt, _ body: () throws -> T) rethrows -> T {
            var limit = rlimit(rlim_cur: size, rlim_max: saved.rlim_max)
            setrlimit(__rlimit_resource_t(RLIMIT_FSIZE.rawValue), &limit)
            defer { setrlimit(__rlimit_resource_t(RLIMIT_FSIZE.rawValue), &saved) }
            return try body()
        }
        var failures = 0, successes = 0
        for size in [0, 1, 100, 4096] + stride(from: 65536, through: 4 << 20, by: 128 << 10) {
            let device = try FakeDevice(self)
            try device.installKeyForge1("vault-50.sealed.txt")
            let old = (device.oldVault.items, device.oldKeys.items)
            // Deux lancements disque plein : le second pourrait effacer l'ancien coffre.
            for _ in 0..<2 {
                do {
                    try limited(UInt(size)) { try device.launch().runOnce() }
                    successes += 1
                } catch {
                    failures += 1
                }
            }
            if !device.oldVault.items.isEmpty { XCTAssertTrue((device.oldVault.items, device.oldKeys.items) == old) }
            let keeper = device.launch()
            try keeper.open(.unlock, with: .none)
            try Vectors.check("vault-50", in: keeper)
            keeper.close()
        }
        XCTAssertGreaterThan(failures, 5)
        XCTAssertGreaterThan(successes, 5)
    }
    #endif

    // MARK: Retour d'arrière-plan

    /// L'authentification gardée ne vaut plus au retour : le coffre est verrouillé, pas en panne.
    @MainActor
    func testExpiredAuthenticationOnlyLocks() async throws {
        let device = try FakeDevice(self), owner = FakeOwner()
        let (store, settings) = device.store(owner)
        _ = await store.proceed(with: .start)
        await eventually("clés protégées") { store.status?.protection == .secureEnclave }
        var policy = settings.policy
        policy.backgroundLock = 60
        try await store.setPolicy(policy)
        store.enterBackground()
        await store.refresh()
        // Les clés, enveloppées autrement : ce que l'ancienne authentification n'ouvre plus.
        let kept = device.own.items
        for role in ["vault", "identity"] { device.own.items[role] = Data([2, 1]) + Data(count: 40) }
        await store.enterForeground()
        XCTAssertEqual(store.phase, .closed)
        XCTAssertEqual(store.status?.state, .closed(nil))
        device.own.items = kept
        let isOpen = await store.unlock()
        XCTAssertTrue(isOpen)
    }
}
