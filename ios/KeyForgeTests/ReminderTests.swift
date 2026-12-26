import XCTest
@testable import KeyForge

/// Les rappels : ce qui sort du coffre, quand, et ce qui les retire. Le vrai cœur, des notifications en mémoire.
@MainActor
final class ReminderTests: XCTestCase {
    private func started(
        _ center: FakeReminders, _ device: FakeDevice
    ) async -> (store: VaultStore, settings: AppSettings) {
        let (store, settings) = device.store(reminders: center)
        let isOpen = await store.proceed(with: .start)
        XCTAssertTrue(isOpen)
        return (store, settings)
    }

    /// Une entrée au titre reconnaissable, qui expire dans `days` jours.
    private func add(_ store: VaultStore, days: Double) async throws -> UUID {
        try await store.change { session in
            var item = newItem(vault: try session.firstVault(), title: "Passeport", payload: .secureNote(SecureNote(content: "x")))
            item.expiresAt = Date().addingTimeInterval(days * 86_400)
            _ = try session.saveItem(item: item)
            return item.id
        }
    }

    // MARK: Ce qui sort

    func testAReminderSaysNothingOfTheVault() async throws {
        let center = FakeReminders(), (store, _) = await started(center, try FakeDevice(self))
        _ = try await add(store, days: 100)
        _ = try await add(store, days: 100)
        let isOn = await store.setReminders(true)
        XCTAssertTrue(isOn)
        let plan = await center.plan
        // Trente jours avant, sept jours avant, le jour même, et la sauvegarde.
        XCTAssertEqual(plan.count, 4)
        XCTAssertEqual(Set(plan.map(\.text)), Set([.expiresInMonth, .expiresInWeek, .expiresToday, .backupDue].map(\ReminderKind.sentence)))
        XCTAssertTrue(plan.allSatisfy { $0.at.hour == 9 && $0.at.year != nil && $0.at.month != nil && $0.at.day != nil })
        for text in plan.map(\.text) {
            XCTAssertFalse(text.contains("Passeport"))
            XCTAssertNil(text.rangeOfCharacter(from: .decimalDigits), "aucun nombre\u{A0}: \(text)")
        }
        let days = plan.compactMap { $0.at.date }
        XCTAssertEqual(days, days.sorted())
    }

    func testSentences() {
        XCTAssertEqual(Set(ReminderKind.allCases.map(\.sentence)).count, ReminderKind.allCases.count)
        let both = PlannedReminder(ReminderDay(year: 2027, month: 3, day: 9, kinds: [.expiresToday, .backupDue]))
        XCTAssertEqual(both.text, "Une échéance tombe aujourd'hui. Votre sauvegarde est à refaire.")
        XCTAssertEqual([both.at.year, both.at.month, both.at.day, both.at.hour], [2027, 3, 9, 9])
        XCTAssertEqual(both.at.calendar?.identifier, .gregorian)
    }

    func testShiftsFollowDaylightSaving() throws {
        let paris = try XCTUnwrap(TimeZone(identifier: "Europe/Paris"))
        let winter = Date(timeIntervalSince1970: 1_798_700_000) // 30 décembre 2026
        let shifts = paris.reminderShifts(from: winter)
        XCTAssertEqual(shifts.count, 21)
        XCTAssertEqual(shifts.prefix(3).map(\.utcOffsetMinutes), [60, 120, 60])
        XCTAssertEqual(shifts[1].from, Date(timeIntervalSince1970: 1_806_195_600)) // 28 mars 2027, 1 h UTC
        XCTAssertEqual(shifts.map(\.from), shifts.map(\.from).sorted())
        let fixed = try XCTUnwrap(TimeZone(secondsFromGMT: 5 * 3_600 + 1_800)).reminderShifts(from: winter)
        XCTAssertEqual(fixed, [ZoneShift(from: winter, utcOffsetMinutes: 330)])
    }

    // MARK: Le réglage

    func testOffByDefaultAndNothingIsAsked() async throws {
        let center = FakeReminders(), device = try FakeDevice(self)
        let (store, settings) = await started(center, device)
        _ = try await add(store, days: 3)
        await store.syncNow()
        XCTAssertFalse(settings.reminders)
        let (requests, replacements) = await (center.requests, center.replacements)
        XCTAssertEqual(requests, 0)
        XCTAssertEqual(replacements, 0)
    }

    func testARefusalLeavesThemOff() async throws {
        for center in [FakeReminders(accepts: false), FakeReminders(.refused)] {
            let (store, settings) = await started(center, try FakeDevice(self))
            let isOn = await store.setReminders(true)
            XCTAssertFalse(isOn)
            XCTAssertFalse(settings.reminders)
            let (permission, plan) = await (store.reminderPermission(), center.plan)
            XCTAssertEqual(permission, .refused)
            XCTAssertTrue(plan.isEmpty)
        }
    }

    // MARK: Leur vie

    /// Refaits après un changement et à l'ouverture, gardés coffre fermé, retirés à la coupure.
    func testTheyFollowTheVault() async throws {
        let center = FakeReminders(), device = try FakeDevice(self)
        var (store, settings) = await started(center, device)
        _ = await store.setReminders(true)
        let first = await center.plan
        XCTAssertTrue(first.isEmpty, "un coffre vide n'a rien à rappeler")
        let id = try await add(store, days: 100)
        await eventually("refaits après l'ajout") { await center.plan.count == 4 }

        let full = await center.plan
        store.lock()
        await store.refresh()
        let locked = await center.plan
        XCTAssertEqual(locked, full, "un coffre fermé garde les derniers")
        // Un autre lancement : le réglage est resté sur l'appareil.
        (store, settings) = device.store(reminders: center)
        XCTAssertTrue(settings.reminders)
        let before = await center.replacements
        let isOpen = await store.unlock()
        XCTAssertTrue(isOpen)
        await eventually("refaits à l'ouverture") { await center.replacements > before }
        let reopened = await center.plan
        XCTAssertEqual(reopened, full)
        try await store.trash([id])
        await eventually("refaits après la suppression") { await center.plan == first }

        _ = try await add(store, days: 100)
        _ = await store.setReminders(false)
        await store.syncNow()
        let off = await center.plan
        XCTAssertTrue(off.isEmpty)
        XCTAssertFalse(AppSettings(defaults: device.defaults).reminders)
    }

    func testErasingTheVaultRemovesThem() async throws {
        let center = FakeReminders(), (store, settings) = await started(center, try FakeDevice(self))
        _ = try await add(store, days: 100)
        _ = await store.setReminders(true)
        let before = await center.plan
        XCTAssertFalse(before.isEmpty)
        try await store.eraseEverything(includingCloud: false)
        let after = await center.plan
        XCTAssertTrue(after.isEmpty)
        XCTAssertTrue(settings.reminders, "un nouveau coffre aura les siens")
    }

    // MARK: Un rappel touché

    func testATappedReminderOpensTheHome() {
        let tap = ReminderTap(), navigation = AppNavigation()
        navigation.start(.closed(nil), fromReminder: tap.take())
        XCTAssertEqual(navigation.destination, .generator)
        tap.note()
        XCTAssertTrue(tap.isWaiting)
        navigation.start(.closed(nil), fromReminder: tap.take())
        XCTAssertEqual(navigation.destination, .home)
        XCTAssertFalse(tap.take(), "une seule fois")
    }
}
