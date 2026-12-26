import XCTest
@testable import KeyForge

/// L'accueil, la sécurité, le journal, la confidentialité et l'entretien : ce que ces écrans décident,
/// contre le vrai cœur.
final class ControlTests: XCTestCase {
    private func login(_ password: String, site: String = "https://exemple.fr") -> Payload {
        .login(Login(username: "ada", password: SecretString(password), urls: [site]))
    }

    private let strong = "vK9#mT2$xQ7!pL4&zR8w"

    @MainActor
    private func started(_ device: FakeDevice, _ owner: FakeOwner = FakeOwner()) async -> (VaultStore, AppSettings) {
        let (store, settings) = device.store(owner)
        let isOpen = await store.proceed(with: .start)
        XCTAssertTrue(isOpen)
        return (store, settings)
    }

    // MARK: Accueil

    @MainActor
    func testEmptyHome() async throws {
        let (store, _) = await started(try FakeDevice(self))
        let digest = try await store.read { try $0.homeDigest() }
        XCTAssertTrue(digest.isEmpty)
        XCTAssertEqual(digest.active, 0)
        let security = try await store.read { try $0.securityDigest() }
        XCTAssertNil(security.report.score)
        XCTAssertNil(security.firstFix, "un coffre vide n'a rien à corriger")
        await eventually("état relu") { store.status?.state.isPlainlyClosed == true }
    }

    @MainActor
    func testHomeAndFirstFix() async throws {
        let (store, _) = await started(try FakeDevice(self))
        let weak = try await store.add(title: "Forum", payload: login("azerty"))
        try await store.add(title: "Banque", payload: login(strong))
        let digest = try await store.read { try $0.homeDigest() }
        XCTAssertFalse(digest.isEmpty)
        XCTAssertEqual(digest.active, 2)
        XCTAssertEqual(digest.names[weak], NamedSubject(name: "Forum", detail: "ada", route: .item(weak)))

        let security = try await store.read { try $0.securityDigest() }
        let fix = try XCTUnwrap(security.firstFix)
        XCTAssertEqual(fix.kind, .weakPassword)
        XCTAssertEqual(fix.route, .item(weak))
        XCTAssertTrue(fix.action.contains("Forum"))
        // Les points des groupes sont tous ceux du score.
        let score = try XCTUnwrap(security.report.score)
        XCTAssertEqual(security.groups.reduce(0) { $0 + $1.points }, 100 - Int(score.value))
        let ranks = security.groups.map(\.id.severity.rank)
        XCTAssertEqual(ranks, ranks.sorted(by: >))

        // Le mot de passe corrigé, reste la sauvegarde.
        var item = try await store.item(weak)
        item.payload = login(strong + "B")
        try await store.save(item)
        let next = try await store.read { try $0.securityDigest() }.firstFix
        XCTAssertEqual(next?.kind, .backupMissing)
        XCTAssertEqual(next?.route, .backUp)

        let standing = BackupStanding(last: nil, findings: security.report.findings)
        XCTAssertEqual(standing.need, .missing)
        XCTAssertEqual(standing.title(), "Jamais sauvegardé")
        XCTAssertTrue(standing.explanation.contains("que sur cet appareil"))
        // Synchronisé, il est aussi dans iCloud : seul le reste serait perdu.
        let synced = BackupStanding(last: nil, findings: security.report.findings, isSynced: true)
        XCTAssertEqual(synced.need, .missing)
        XCTAssertFalse(synced.explanation.contains("que sur cet appareil"))
        XCTAssertTrue(synced.explanation.contains("fichiers joints"))
    }

    @MainActor
    func testReusedPasswordsStayTogether() async throws {
        let (store, _) = await started(try FakeDevice(self))
        for (title, password) in [("A", strong), ("B", strong), ("C", strong + "é#1Z"), ("D", strong + "é#1Z")] {
            try await store.add(title: title, payload: login(password, site: "https://\(title).fr"))
        }
        let digest = try await store.read { try $0.securityDigest() }
        let reused = try XCTUnwrap(digest.groups.first { $0.id.kind == .reusedPassword })
        XCTAssertTrue(reused.isShared)
        XCTAssertEqual(reused.clusters.count, 2)
        let titles = Set(reused.clusters.map { Set($0.compactMap { digest.names[$0.id]?.name }) })
        XCTAssertEqual(titles, [["A", "B"], ["C", "D"]])
    }

    /// Le même secret dans deux environnements : un constat, ses deux entrées ensemble.
    @MainActor
    func testSharedSecretsStayTogether() async throws {
        let (store, _) = await started(try FakeDevice(self))
        let file = try Dotenv.parse(text: SecretString("DB_PASSWORD=\"\(strong)\"\n"))
        try await store.change { session in
            let project = try session.createProject(name: "Boutique", description: "")
            for environment in ["test", "production"] {
                _ = try session.importDotenv(project: project, environment: environment, vault: session.firstVault(), file: file)
            }
        }
        let digest = try await store.read { try $0.securityDigest() }
        let shared = try XCTUnwrap(digest.groups.first { $0.id.kind == .sharedSecret })
        XCTAssertTrue(shared.isShared)
        let named = try XCTUnwrap(shared.clusters.first).map { digest.names[$0.id] }
        XCTAssertEqual(Set(named.compactMap { $0?.detail }), ["test", "production"], "chacun dit son environnement")
        XCTAssertTrue(named.allSatisfy { $0?.route != nil })
    }

    @MainActor
    func testBrocolisOnTheHome() async throws {
        let (store, _) = await started(try FakeDevice(self))
        let first = try await store.read { try $0.homeDigest() }.brocolis
        XCTAssertEqual(first, BrocolisStanding(identity: nil, toFile: 0, toVerify: 0))
        XCTAssertEqual(first.lines.map(\.title), ["Identité à créer"])
        let own = try await store.change(.none) { try $0.identityPublicKey(id: $0.ensureIdentity().id) }

        let (friend, _) = await started(try FakeDevice(self))
        let folder = FileManager.default.temporaryDirectory
        let (token, bundle) = try await friend.change(.none) { session in
            let sealed = try session.seal(.text("x"), for: .bundle(own, name: "Ada"), directory: folder)
            return (sealed.token, try session.identityPublicKey(id: session.ensureIdentity().id))
        }
        try await store.change {
            _ = try $0.openMessages(token)
            _ = try $0.addContact(name: "Grace", bundle: bundle)
        }
        let standing = try await store.read { try $0.homeDigest() }.brocolis
        XCTAssertEqual(standing, BrocolisStanding(identity: .inService, toFile: 1, toVerify: 1))
        XCTAssertEqual(standing.lines.map(\.title), ["Identité prête", "1 message à ranger", "1 contact à vérifier"])
        XCTAssertEqual(standing.lines.map(\.needsCare), [false, true, true])
    }

    func testBackupStanding() {
        let now = Date()
        func record(_ days: Double, verified: Bool) -> BackupRecord {
            BackupRecord(
                id: UUID(), createdAt: now.addingTimeInterval(-days * 86_400), mode: .complete, items: 3, size: 1_024,
                sha256: "", verifiedAt: verified ? now : nil
            )
        }
        func finding(_ kind: FindingKind, _ count: Int = 1) -> SecurityFinding {
            SecurityFinding(
                kind: kind, title: "", advice: "", severity: .medium, subjects: (0..<count).map { _ in .item(UUID()) }
            )
        }
        let fresh = BackupStanding(last: record(0, verified: true), findings: [])
        XCTAssertEqual(fresh.need, .none)
        XCTAssertEqual(fresh.title(now: now), "Dernière sauvegarde aujourd'hui")
        let unread = BackupStanding(last: record(0, verified: false), findings: [finding(.backupUnverified)])
        XCTAssertEqual(unread.need, .unverified)
        XCTAssertFalse(unread.explanation.contains("jamais"), "KeyForge l'a relue en l'écrivant")
        let changed = BackupStanding(last: record(1, verified: true), findings: [finding(.backupOutdated, 3)])
        XCTAssertEqual(changed.need, .outdated(3))
        XCTAssertTrue(changed.explanation.hasPrefix("3 éléments"))
        XCTAssertEqual(
            BackupStanding(last: record(40, verified: false), findings: [finding(.backupStale), finding(.backupOutdated)]).need,
            .stale
        )
    }

    func testRelativeDays() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "Europe/Paris"))
        // Une heure du matin : la veille à 23 h, c'est hier, deux heures plus tôt.
        let now = try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: 3, day: 10, hour: 1)))
        func day(_ offset: Double) -> String { now.addingTimeInterval(offset * 3_600).relativeDay(to: now, calendar: calendar) }
        XCTAssertEqual(day(0), "aujourd'hui")
        XCTAssertEqual(day(-2), "hier")
        XCTAssertEqual(day(24), "demain")
        XCTAssertEqual(day(-24 * 5), "il y a 5 jours")
        XCTAssertEqual(day(24 * 7), "dans 7 jours")
        XCTAssertTrue(day(-24 * 60).hasPrefix("le "))
    }

    /// Le coffre des captures donne quelque chose à montrer à chaque écran.
    @MainActor
    func testSampleVault() async throws {
        let store = try FakeDevice(self).store().0
        try await store.startNew()
        let sample = try await SampleVault.fill(store, for: self)
        let home = try await store.read { try $0.homeDigest() }
        XCTAssertEqual(Set(home.overview.items.map(\.kind)).count, 7)
        XCTAssertEqual(home.overview.trashed, 1)
        XCTAssertNotNil(home.overview.lastBackup)
        XCTAssertFalse(home.overview.deadlines.isEmpty)
        let waiting = try await store.read { try $0.inbox() }
        XCTAssertEqual(waiting.count, 1)
        let due = try await store.read { try $0.developerOverview().due.map(\.item) }
        XCTAssertEqual(due, [sample.secret])
        let bank = try sample.item("Banque")
        let revisions = try await store.revisions(of: bank)
        XCTAssertEqual(revisions.count, 1)
        let (contact, identity) = (sample.contact, sample.identity)
        let names = try await store.read { try $0.names(of: [contact, identity]) }
        XCTAssertEqual(Set(names.values.map(\.name)), ["Grace", "MacBook"])
    }

    // MARK: Navigation

    @MainActor
    func testNavigation() {
        XCTAssertEqual(AppDestination.sidebar.count, 9, "un chiffre du clavier par destination")
        XCTAssertEqual(Set(AppDestination.sidebar).count, 9)
        let navigation = AppNavigation()
        let first: [(StartupState?, AppDestination)] = [
            (nil, .generator), (.closed(nil), .generator), (.closed(.renewal), .generator),
            (.fresh(.none), .home), (.upgrade(.vault), .home), (.blocked(.databaseMissing), .home),
        ]
        for (state, expected) in first {
            navigation.start(state)
            XCTAssertEqual(navigation.destination, expected, "\(String(describing: state))")
        }

        navigation.open(.trash)
        XCTAssertEqual(navigation.destination, .vault)
        XCTAssertEqual(navigation.vaultPath, [.list(.trashed)])
        navigation.open(.vault)
        XCTAssertEqual(navigation.vaultPath, [], "le coffre s'ouvre sur sa liste")
        navigation.open(.codes)
        XCTAssertEqual(navigation.vaultPath, [.codes])
        navigation.open(.generator)
        XCTAssertEqual(navigation.destination, .generator)
        XCTAssertEqual(navigation.vaultPath, [.codes], "changer d'écran garde celui qu'on quitte")

        // Un outil : poussé depuis la page Outils sur iPhone, déplié dans la barre latérale sur iPad.
        XCTAssertFalse(ControlRoute.tool(.sharing).isPage)
        navigation.open(.tool(.sharing))
        XCTAssertEqual(navigation.destination, .tools)
        XCTAssertEqual(navigation.tool, .sharing)
        let pad = AppNavigation()
        pad.hasSidebar = true
        pad.open(.tool(.sharing))
        XCTAssertEqual(pad.destination, .tool(.sharing))
        navigation.open(.generator)

        // La fiche de ce qui vient d'être ajouté ; plusieurs à la fois ne déplacent personne.
        let id = UUID()
        navigation.showAdded([id, UUID()])
        navigation.showAdded([])
        XCTAssertEqual(navigation.destination, .generator)
        XCTAssertNil(navigation.arriving)
        navigation.showAdded([id])
        XCTAssertEqual(navigation.destination, .vault)
        XCTAssertEqual(navigation.vaultPath, [])
        XCTAssertEqual(navigation.arriving, id)

        // Un code ajouté depuis la liste des codes s'y voit déjà ; venu d'ailleurs, il se montre.
        navigation.open(.codes)
        navigation.arriving = nil
        navigation.showAdded([id], as: .otp)
        XCTAssertEqual(navigation.vaultPath, [.codes])
        XCTAssertNil(navigation.arriving)
        navigation.showAdded([id], as: .login)
        XCTAssertEqual(navigation.vaultPath, [])
        XCTAssertEqual(navigation.arriving, id)
        (navigation.vaultPath, navigation.destination, navigation.arriving) = ([.codes], .home, nil)
        navigation.showAdded([id], as: .otp)
        XCTAssertEqual(navigation.destination, .vault)
        XCTAssertEqual(navigation.arriving, id)
        XCTAssertNotEqual(AppSheet.newItem(.login, in: id), .newItem(.login), "le coffre d'arrivée compte")

        let sheets: [(ControlRoute, AppSheet)] = [
            (.newItem(.document), .newItem(.document)), (.share, .send), (.backUp, .backUp),
            (.verifyBackup, .verifyBackup), (.restore, .restore),
        ]
        for (route, sheet) in sheets {
            XCTAssertFalse(route.isPage)
            navigation.open(route)
            XCTAssertEqual(navigation.sheet, sheet)
        }
        // Verrouiller ne referme que ce qui vient du coffre.
        XCTAssertTrue(ControlRoute.sync.worksWhileLocked)
        XCTAssertFalse(ControlRoute.identity(UUID()).worksWhileLocked)
        XCTAssertFalse(ControlRoute.backUp.worksWhileLocked)
        // Chaque outil et chaque onglet a son nom et son symbole.
        let all = AppDestination.tabs + AppTool.allCases.map(AppDestination.tool)
        XCTAssertEqual(Set(all.map(\.title)).count, all.count)
        XCTAssertEqual(Set(all.map(\.symbol)).count, all.count)
    }

    // MARK: Journal

    @MainActor
    func testJournal() async throws {
        let (store, _) = await started(try FakeDevice(self))
        let id = try await store.add(title: "Banque", payload: login(strong))
        await store.noteSecretAccess(id)
        await store.noteSecretAccess(id)
        let all = try await store.read { try $0.journalPage(JournalChoice()) }
        XCTAssertFalse(all.hasMore)
        XCTAssertEqual(all.days().count, 1)
        XCTAssertEqual(all.days().flatMap(\.entries), all.entries)
        XCTAssertFalse(all.highlights().contains { $0.hasSuffix("× ") }, "chaque type a son nom")
        let access = try XCTUnwrap(all.entries.first { $0.kind == .secretAccessed })
        XCTAssertEqual(access.detail(all.names), "Banque · 2 fois")

        let usage = try await store.read { try $0.journalPage(JournalChoice(category: .usage)) }
        XCTAssertEqual(usage.entries.map(\.kind), [.secretAccessed])
        XCTAssertEqual(usage.summary.total, 2)
        let first = try await store.read { try $0.journalPage(JournalChoice(limit: 1)) }
        XCTAssertEqual(first.entries.count, 1)
        XCTAssertTrue(first.hasMore)
        XCTAssertEqual(first.summary.total, all.summary.total, "le résumé ne dépend pas de la page")
        let today = try await store.read { try $0.journalPage(JournalChoice(period: .today)) }
        XCTAssertEqual(today.entries, all.entries)

        let erased = try await store.change(.none) { try $0.clearJournal() }
        XCTAssertGreaterThan(erased, 1)
        let after = try await store.read { try $0.journalPage(JournalChoice()) }
        XCTAssertEqual(after.entries.map(\.kind), [.journalCleared])
        XCTAssertEqual(after.entries.first?.detail(after.names), counted(Int(erased), "ligne", "lignes"))
    }

    // MARK: Fuites

    /// L'empreinte SHA-1 de « password ».
    private let leaked = "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8:12\r\n"

    private func list(_ text: String) throws -> URL {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("liste-\(UUID()).txt")
        try Data(text.utf8).write(to: file)
        addTeardownBlock { try? FileManager.default.removeItem(at: file) }
        return file
    }

    @MainActor
    func testLeakCheck() async throws {
        let (store, _) = await started(try FakeDevice(self))
        let id = try await store.add(title: "Forum", payload: login("password"))
        try await store.add(title: "Banque", payload: login(strong))
        let check = LeakCheck()
        await check.start(try list(leaked), in: store)
        guard case .done(let outcome) = check.phase else { return XCTFail("\(check.phase)") }
        XCTAssertEqual(outcome.report.passwords, 2)
        XCTAssertEqual(outcome.report.exposed, [LeakedPassword(item: id, seen: 12)])
        XCTAssertEqual(outcome.names[id]?.name, "Forum")
        XCTAssertFalse(check.isRunning || check.operation.isRunning)

        await check.start(try list("ce n'est pas une liste"), in: store)
        guard case .stopped(let message) = check.phase else { return XCTFail("\(check.phase)") }
        XCTAssertFalse(message.isEmpty)
        await check.start(URL(fileURLWithPath: "/nulle/part.txt"), in: store)
        guard case .stopped = check.phase else { return XCTFail("\(check.phase)") }
    }

    /// Une liste assez longue pour voir son avancement, puis l'arrêter.
    @MainActor
    private func slowCheck(_ store: VaultStore) async throws -> (LeakCheck, Task<Void, Never>) {
        let file = try list("")
        let handle = try FileHandle(forWritingTo: file)
        let block = Data(String(repeating: "00000000000000000000000000000000000000AA:1\n", count: 100_000).utf8)
        // Un demi-gigaoctet : le cœur optimisé en lit des centaines de mégaoctets par seconde.
        for _ in 0..<120 { try handle.write(contentsOf: block) }
        try handle.close()
        let check = LeakCheck()
        let work = Task { await check.start(file, in: store) }
        await eventually("avancement") {
            let progress = check.operation.progress
            return progress.step == .reading && progress.percent ?? 0 > 0 || !check.isRunning && check.phase != .idle
        }
        guard check.isRunning else { throw XCTSkip("trop rapide sur ce banc") }
        XCTAssertLessThanOrEqual(try XCTUnwrap(check.operation.progress.percent), 100)
        return (check, work)
    }

    @MainActor
    func testLeakCheckStops() async throws {
        let (store, _) = await started(try FakeDevice(self))
        try await store.add(title: "Forum", payload: login("password"))
        let (check, work) = try await slowCheck(store)
        check.cancel()
        await work.value
        XCTAssertEqual(check.phase, .cancelled)
        XCTAssertTrue(store.isOpen)
        let count = try await store.items(ItemQuery(filter: ItemFilter(state: .active), sort: .title)).count
        XCTAssertEqual(count, 1, "le coffre répond de nouveau")
    }

    /// Verrouiller n'attend pas la fin de la liste.
    @MainActor
    func testLockingStopsTheLeakCheck() async throws {
        let (store, _) = await started(try FakeDevice(self))
        try await store.add(title: "Forum", payload: login("password"))
        let (check, work) = try await slowCheck(store)
        store.lock()
        await work.value
        guard case .stopped(let message) = check.phase else { return XCTFail("\(check.phase)") }
        XCTAssertTrue(message.contains("s'est fermé"), message)
        await store.refresh()
        XCTAssertEqual(store.phase, .closed)
    }

    /// Arrêter avant que le cœur ne commence.
    @MainActor
    func testStoppingEarly() async throws {
        let (store, _) = await started(try FakeDevice(self))
        let check = LeakCheck()
        await check.start(try list(leaked), in: store) { _ in await check.cancel() }
        XCTAssertEqual(check.phase, .cancelled)
        // La liste arrive encore d'iCloud Drive : l'attente s'arrête aussi.
        await check.start(try list(leaked), in: store) { _ in
            Task { await check.cancel() }
            try await Task.sleep(for: .seconds(60))
        }
        XCTAssertEqual(check.phase, .cancelled)
        await check.start(try list(leaked), in: store)
        guard case .done = check.phase else { return XCTFail("elle se refait\u{A0}: \(check.phase)") }
    }

    // MARK: Confidentialité

    func testEverySettingIsReachable() {
        let infos = privacySettings()
        XCTAssertEqual(infos.map(\.setting), PrivacySetting.allCases)
        XCTAssertEqual(Set(PrivacySetting.allCases.map(\.symbol)).count, infos.count)
        let policy = privacyLevels()[0].policy
        for info in infos {
            switch info.setting.value {
            case .seconds(let path):
                let choices = info.choices(current: policy[keyPath: path])
                XCTAssertEqual(choices.first, info.minSeconds, info.name)
                XCTAssertEqual(choices.last, info.maxSeconds, info.name)
                XCTAssertTrue(choices.contains(policy[keyPath: path]), info.name)
                XCTAssertNotNil(info.boundsLabel)
                XCTAssertEqual(Set(choices.map(info.setting.label)).count, choices.count, info.name)
            case .flag:
                XCTAssertNil(info.boundsLabel, info.name)
            }
        }
    }

    /// Chaque accès dit son état, et mène à ce qui le change.
    func testAccesses() {
        for camera in [SystemAccess.Camera.unasked, .allowed, .refused, .restricted] {
            for biometry in [SystemAccess.Biometry.allowed("Face ID"), .refused("Face ID"), .unused, .noPasscode] {
                let lines = SystemAccess(camera: camera, biometry: biometry, fillsPasswords: true).lines(sync: SyncStatus())
                XCTAssertEqual(lines.count, 5)
                XCTAssertEqual(Set(lines.map(\.id)).count, 5)
                XCTAssertTrue(lines.allSatisfy { !$0.detail.isEmpty })
                XCTAssertEqual(lines[0].isRefused, camera == .refused || camera == .restricted)
                XCTAssertEqual(lines[2].link, .page(.autofill))
                XCTAssertEqual(lines[3].link, .page(.sync))
            }
        }
        let refused = SystemAccess(camera: .refused, biometry: .refused("Face ID"), notifications: .refused)
            .lines(sync: SyncStatus(mode: .on))
        XCTAssertEqual(refused.map(\.link), [.systemSettings, .systemSettings, .page(.autofill), .page(.sync), .systemSettings])
        XCTAssertTrue(refused[4].isRefused)
        // Deux « Réglages » se confondraient : ceux d'iOS donnent un accès, ceux de KeyForge activent un rappel.
        for line in refused where line.link == .systemSettings {
            XCTAssertTrue(line.detail.contains("les réglages d'iOS"), line.title)
        }
        let granted = SystemAccess(notifications: .granted).lines(sync: SyncStatus())[4].detail
        XCTAssertTrue(granted.contains("les réglages de KeyForge"))
        for permission in [ReminderPermission.unasked, .granted] {
            XCTAssertFalse(SystemAccess(notifications: permission).lines(sync: SyncStatus())[4].isRefused)
        }
        XCTAssertEqual(refused[1].title, "Face ID")
        XCTAssertEqual(refused[3].detail, "Coffre synchronisé")
    }

    /// Chaque chemin désigne le bon réglage : l'app et le cœur jugent pareil d'un affaiblissement.
    func testWeakeningMatchesTheCore() {
        let maximal = privacyLevels()[2].policy
        for info in privacySettings() {
            var policy = maximal
            switch info.setting.value {
            case .seconds(let path): policy[keyPath: path] = info.maxSeconds ?? 0
            case .flag(let path): policy[keyPath: path] = false
            }
            XCTAssertEqual(privacyMissing(policy: policy, level: .maximal), [info.setting], info.name)
            XCTAssertEqual(policy.weaker(than: maximal), [info.setting], info.name)
            XCTAssertTrue(policyChangeRequiresAuthentication(current: maximal, new: policy, lastAuthenticatedAt: Date()))
            XCTAssertEqual(maximal.weaker(than: policy), [])
            XCTAssertEqual(policy.hardened(to: maximal), maximal)
        }
        for level in privacyLevels() {
            XCTAssertEqual(privacyLevel(policy: maximal.hardened(to: level.policy)), .maximal)
        }
    }

    @MainActor
    func testHardeningIsFreeWhenAllowed() async throws {
        let owner = FakeOwner()
        let (store, settings) = await started(try FakeDevice(self), owner)
        var policy = settings.policy
        policy.authToChangeSettings = false
        try await store.setPolicy(policy)
        let requests = owner.requests
        policy = policy.hardened(to: privacyLevels()[1].policy)
        policy.authToChangeSettings = false
        try await store.setPolicy(policy)
        XCTAssertEqual(owner.requests, requests, "durcir ne demande rien")
        policy.revealTimeout = 60
        try await store.setPolicy(policy)
        XCTAssertEqual(owner.requests, requests + 1, "affaiblir demande toujours")
    }

    // MARK: Entretien

    @MainActor
    func testCare() async throws {
        let device = try FakeDevice(self)
        let (store, _) = await started(device)
        let file = try list("contenu du document")
        let id = try await store.change { session in
            try session.addDocument(file: file, document: NewDocument(vault: try session.firstVault(), mime: "text/plain", title: "Bail", fileName: "bail.txt"))
        }
        let care = VaultCare()
        await care.loadDates(store)
        let before = try XCTUnwrap(care.dates)

        await care.check(store)
        guard case .checked(let sound) = care.outcome else { return XCTFail("\(String(describing: care.outcome))") }
        XCTAssertTrue(sound.isSound)
        XCTAssertGreaterThan(sound.report.records, 0)
        XCTAssertNil(care.work)
        await care.compact(store)
        guard case .compacted = care.outcome else { return XCTFail("\(String(describing: care.outcome))") }

        await eventually("clés rangées") { store.status?.protection == .secureEnclave }
        await care.renew(store, resealing: true)
        XCTAssertEqual(care.outcome, .renewed(resealed: true))
        let after = try XCTUnwrap(care.dates)
        XCTAssertGreaterThan(after.master, before.master)
        XCTAssertGreaterThan(after.data, before.data)

        await care.renew(store, resealing: false)
        XCTAssertEqual(care.outcome, .renewed(resealed: false))
        XCTAssertTrue(store.isOpen)
        let last = try XCTUnwrap(care.dates)
        XCTAssertGreaterThan(last.master, after.master)
        XCTAssertEqual(last.data, after.data)

        // Un fichier disparu se nomme, et mène à son entrée.
        let blobs = device.folder.url.appendingPathComponent("blobs")
        for name in try FileManager.default.contentsOfDirectory(atPath: blobs.path) {
            try FileManager.default.removeItem(at: blobs.appendingPathComponent(name))
        }
        await care.check(store)
        guard case .checked(let damaged) = care.outcome else { return XCTFail("\(String(describing: care.outcome))") }
        XCTAssertEqual(damaged.damaged.flatMap(\.items).map(\.title), ["Bail"])
        XCTAssertEqual(damaged.damaged.flatMap(\.items).map(\.id), [id])
        XCTAssertEqual(damaged.damaged.map(\.isMissing), [true])
        care.forgetContent()
        XCTAssertNil(care.outcome)
        XCTAssertNil(care.dates)
    }

    @MainActor
    func testRefusedRenewalChangesNothing() async throws {
        let owner = FakeOwner()
        let (store, _) = await started(try FakeDevice(self), owner)
        await eventually("clés rangées") { store.status?.protection == .secureEnclave }
        owner.accepts = false
        let care = VaultCare()
        await care.renew(store, resealing: true)
        XCTAssertNil(care.outcome, "un refus n'est pas un échec")
        XCTAssertTrue(store.isOpen)
    }

    /// Un renouvellement coupé après chacun de ses gestes : expliqué, puis terminé à l'ouverture.
    @MainActor
    func testInterruptedRenewal() async throws {
        let device = try FakeDevice(self)
        let (store, _) = await started(device)
        try await store.add(title: "Banque", payload: login(strong))
        await eventually("clés rangées") { store.status?.protection == .secureEnclave }
        var interruptions = 0
        for step in 0..<60 {
            _ = await store.unlock()
            // Rien d'autre ne doit compter ses gestes.
            await store.syncNow()
            let care = VaultCare()
            device.cut.launch(killedAfter: step)
            await care.renew(store, resealing: false)
            device.cut.launch()
            if case .renewed = care.outcome { break }
            guard case .failed(.renewing, _, _) = care.outcome else { return XCTFail("\(String(describing: care.outcome))") }
            await store.refresh()
            XCTAssertEqual(store.phase, .closed)
            guard store.status?.state == .closed(.renewal) else { continue }
            interruptions += 1
            XCTAssertTrue(store.status?.state.isPlainlyClosed == true)
            XCTAssertNotNil(store.status?.state.interruptionNote)
            await care.resume(store)
            XCTAssertEqual(care.outcome, .resumed, "geste \(step)")
            await eventually("renouvellement terminé, geste \(step)") { (try? device.ring.state()) == .ready }
            let titles = try await store.read { try $0.titles() }
            XCTAssertEqual(titles, ["Banque"])
        }
        XCTAssertGreaterThan(interruptions, 0)
    }

    func testGuide() {
        XCTAssertEqual(Set(Protection.all.map(\.title)).count, Protection.all.count)
        for protection in Protection.all {
            XCTAssertFalse(protection.plain.isEmpty)
            XCTAssertFalse(protection.algorithms.isEmpty)
        }
    }
}
