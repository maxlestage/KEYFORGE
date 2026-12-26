import Foundation

@Sendable func backupAndRestore(_ workspace: Workspace) throws {
    let session = try workspace.session()
    let id = try session.add("Banque", Login(username: "ada", password: "hunter2"))
    let text = try workspace.write("contrat.txt", "contenu du contrat")
    let document = try session.addDocument(
        file: text, document: NewDocument(vault: try session.home(), mime: "text/plain", title: "Contrat"))
    let file = workspace.file("copie.keyforge")
    let phrase: SecretString = "une longue phrase pour la sauvegarde"

    let request = BackupRequest(scope: .archive, cost: .minimum)
    try fails(.weakPassphrase) { try session.createBackup(file: file, phrase: "court", request: request) }
    let report = try session.createBackup(file: file, phrase: phrase, request: request)
    try equal(report.record.items, 2)
    try check(report.recorded && report.omitted.isEmpty && report.record.verifiedAt == nil)
    try equal(try inspectBackup(file: file).format, .keyForge)
    try check(try session.verifyBackup(file: file, phrase: phrase, limit: nil).known)
    try check(try some(try session.backups().first).verifiedAt != nil)
    try fails(.wrongPassphrase) { try session.openBackup(file: file, phrase: "une autre phrase bien longue", limit: nil) }

    // Sur un autre appareil : aperçu, puis restauration.
    let other = try workspace.session("autre")
    let backup = try other.openBackup(file: file, phrase: phrase, limit: nil)
    try equal(backup.preview().items, 2)
    try equal(backup.preview().files, 1)
    let changes = try other.previewRestore(backup: backup, strategy: .merge)
    try check(changes.summary.created >= 3 && changes.deleted.isEmpty)
    try equal(try other.active().count, 0)
    let restored = try other.restoreBackup(backup: backup, strategy: .merge)
    try check(restored.verified)
    try equal(try other.login(id).password, "hunter2")
    try equal(try String(contentsOf: try other.exportDocument(id: document), encoding: .utf8), "contenu du contrat")

    // Suivre, et arrêter depuis une autre tâche : rien ne reste.
    let tracker = OperationTracker()
    try equal(tracker.progress().step, .waiting)
    _ = try session.verifyBackup(file: file, phrase: phrase, limit: nil, tracker: tracker)
    try equal(tracker.progress().step, .finished)
    try equal(tracker.progress().fraction, 1)
    let stopped = OperationTracker()
    stopped.cancel()
    let partial = workspace.file("arretee.keyforge")
    try fails(.cancelled) { try session.createBackup(file: partial, phrase: phrase, request: request, tracker: stopped) }
    try check(stopped.isCancelled() && !FileManager.default.fileExists(atPath: partial.path))
    try fails(.cancelled) { try other.openBackup(file: file, phrase: phrase, limit: nil, tracker: stopped) }
    try fails(.cancelled) { try other.restoreBackup(backup: backup, strategy: .merge, tracker: stopped) }
    try fails(.cancelled) { try session.damagedDocuments(tracker: stopped) }
    try equal(try sweepUnfinishedBackups(directory: workspace.folder), 0)

    // Verrouiller ferme la sauvegarde ouverte.
    other.prepareToLock()
    try fails(.locked) { try other.damagedDocuments() }
    _ = try other.lock()
    let third = try workspace.session("encore")
    try fails(.locked) { try third.previewRestore(backup: backup, strategy: .merge) }

    // Une partie seulement.
    let part = workspace.file("partie.keyforge")
    let selection = BackupSelection(items: [id])
    let selective = BackupRequest(scope: .selective(selection), cost: .minimum)
    try equal(try session.createBackup(file: part, phrase: phrase, request: selective).record.items, 1)
}

@Sendable func documentsAndTransfer(_ workspace: Workspace) throws {
    let session = try workspace.session()
    let vault = try session.home()
    let first = try workspace.write("a.txt", "un"), second = try workspace.write("b.txt", "deux")
    let id = try session.addDocument(file: first, document: NewDocument(vault: vault, mime: "text/plain"))
    try equal(try session.document(id: id).size, 2)
    try equal(try session.replaceDocument(id: id, file: second, fileName: "b.txt", mime: "text/plain"), .updated)
    try session.verifyDocument(id: id)
    try equal(try session.damagedDocuments(), [])
    let version = try some(try session.revisions(id: id).first)
    let copy = try session.exportDocumentVersion(revision: version.id)
    try equal(try String(contentsOf: copy, encoding: .utf8), "un")
    // Suivis, et arrêtés : rien ne reste.
    let tracker = OperationTracker(), stopped = OperationTracker()
    _ = try session.exportDocument(id: id, tracker: tracker)
    try check(tracker.progress().step == .finished && tracker.progress().fraction == 1)
    stopped.cancel()
    let document = NewDocument(vault: vault, mime: "text/plain")
    try fails(.cancelled) { try session.addDocument(file: first, document: document, tracker: stopped) }
    try fails(.cancelled) { try session.exportDocument(id: id, tracker: stopped) }
    try fails(.cancelled) { try session.exportDocumentVersion(revision: version.id, tracker: stopped) }
    try fails(.cancelled) {
        try session.replaceDocument(id: id, file: first, fileName: "a.txt", mime: "text/plain", tracker: stopped)
    }
    try equal(try session.active().count, 1)
    try session.clearExports()
    try check(!FileManager.default.fileExists(atPath: copy.path), "copie en clair effacée")

    let csv = try workspace.write("apple.csv", """
        Title,URL,Username,Password,Notes,OTPAuth
        Banque,https://banque.fr,ada,hunter2,,
        Banque,https://banque.fr,ada,hunter2,,
        Mail,https://mail.fr,ada,"a,b""c",note,

        """)
    let pending = try session.readImport(file: csv, options: ImportOptions())
    let preview = try session.previewImport(pending: pending, vault: vault)
    try equal(preview.lines.map(\.status), [.new, .duplicate, .new])
    let outcome = try session.importItems(pending: pending, vault: vault)
    try equal(outcome.created.count, 2)
    try equal(outcome.duplicates, 1)
    pending.close()
    try fails(.locked) { try session.previewImport(pending: pending, vault: vault) }

    // Un CSV inconnu : l'utilisateur désigne les colonnes.
    let unknown = try workspace.write("x.csv", "alpha;beta;gamma\nForum;ada;s3cret\n")
    try fails(.unsupported) { try session.readImport(file: unknown, options: ImportOptions()) }
    var columns = try readCsvColumns(file: unknown)
    try equal(columns.names, ["alpha", "beta", "gamma"])
    columns.suggested.hasHeader = true
    (columns.suggested.title, columns.suggested.username, columns.suggested.password) = (0, 1, 2)
    let chosen = try session.readImport(file: unknown, options: ImportOptions(columns: columns.suggested))
    let forum = try some(try session.importItems(pending: chosen, vault: vault).created.first)
    try equal(try session.login(forum).password, "s3cret")

    let export = try session.exportPlaintext(format: .csv, filter: ItemFilter(state: .active))
    try equal(export.count, 4)
    try equal(export.documents, [id])
    try check(try String(contentsOf: export.path, encoding: .utf8).contains("hunter2"))
    _ = try session.lock()
    try check(!FileManager.default.fileExists(atPath: export.path.path), "export effacé au verrouillage")
}

@Sendable func migration(_ workspace: Workspace) throws {
    struct Entry: Decodable {
        let title: String, username: String, password: String
        let id: UUID, createdAt: Double, favorite: Bool
    }
    let folder = URL(fileURLWithPath: CommandLine.arguments[1]).appendingPathComponent("legacy")
    func read(_ name: String) throws -> Data { try Data(contentsOf: folder.appendingPathComponent(name)) }
    let secrets = try JSONDecoder().decode([String: String].self, from: try read("secrets.json"))
    let hex = Array(try some(secrets["vaultKeyHex"]))
    let key = Data(stride(from: 0, to: hex.count, by: 2).map { UInt8(String(hex[$0...$0 + 1]), radix: 16)! })
    let expected = try JSONDecoder().decode([Entry].self, from: try read("vault-50.expected.json"))

    let session = try workspace.session()
    let sources = KeyForge1Sources(
        vault: SecretBytes(try read("vault-50.sealed.txt")), key: SecretBytes(key),
        identity: SecretBytes(try read("device.json")), settings: #"{"settings.clipboardExpiry": 60}"#)
    var wrong = sources
    wrong.key = SecretBytes(Data(repeating: 1, count: 32))
    try fails(.wrongKey) { try session.migrateKeyforge1(sources: wrong) }
    try equal(try session.active().count, 0)
    try equal(try unreadableKeyforge1Sources(sources: wrong).map(\.source), [.key])
    try check(try unreadableKeyforge1Sources(sources: sources).isEmpty)

    let report = try session.migrateKeyforge1(sources: sources)
    try check(report.verified && report.settings && report.identity != nil)
    try equal(report.created, expected.count)
    for entry in expected {
        let item = try session.item(id: entry.id)
        guard case .login(let login) = item.payload else { throw CheckFailed(message: "type") }
        try equal(item.title, entry.title)
        try equal(login.username, entry.username)
        try equal(login.password.value, entry.password)
        try equal(item.favorite, entry.favorite)
        try equal((item.createdAt.timeIntervalSince1970 * 1000).rounded(), entry.createdAt)
    }
    try equal(try session.policy().clipboardClear, 60)
    // La rejouer n'ajoute rien.
    let generation = try session.generation()
    try equal(try session.migrateKeyforge1(sources: sources).created, 0)
    try equal(try session.generation(), generation)

    // Et une sauvegarde de KeyForge 1 s'ouvre comme les autres.
    let backup = try session.openBackup(
        file: folder.appendingPathComponent("backup-v4.txt"), phrase: SecretString(try some(secrets["phrase"])),
        limit: nil)
    try check(backup.preview().items > 0)
    let verified = try session.verifyBackup(
        file: folder.appendingPathComponent("backup-v4.txt"), phrase: SecretString(try some(secrets["phrase"])),
        limit: nil)
    try check(!verified.known && verified.preview.items == backup.preview().items)
}

@Sendable func projects(_ workspace: Workspace) throws {
    let session = try workspace.session()
    let vault = try session.home()
    let project = try session.createProject(name: "Boutique")
    let names = try some(try session.projects().first).environments.map(\.name)
    try equal(names, ["développement", "test", "production"])
    try session.reorderEnvironments(project: project, order: ["production", "test", "développement"])
    try equal(try some(try session.projects().first).environments.first?.name, "production")
    try fails(.invalid) { try session.reorderEnvironments(project: project, order: ["production"]) }
    let file = try Dotenv.parse(text: "export API_KEY='abc # d'\nVIDE=\nfaux\nPORT=80 # commentaire\n")
    try equal(file.names(), ["API_KEY", "PORT", "VIDE"])
    try equal(file.issues().map(\.line), [3])
    let changes = try session.previewDotenv(project: project, environment: "test", vault: vault, file: file)
    try equal(changes.created.sorted(), ["API_KEY", "PORT"])
    try equal(try session.importDotenv(project: project, environment: "test", vault: vault, file: file), changes)
    try equal(
        try session.fillWithTestSecrets(
            project: project, source: "test", target: "développement", vault: vault, kind: .token), 2)
    let comparison = try session.compareEnvironments(project: project, left: "test", right: "développement")
    try equal(comparison.different.sorted(), ["API_KEY", "PORT"])
    let secrets = try session.environmentSecrets(project: project, environment: "test")
    let key = try some(secrets.first { $0.name == "API_KEY" }).item.id
    try equal(try session.setRotation(id: key, everyDays: 10), .updated)
    try equal(try session.dueSecrets().map(\.item), [key])
    try equal(try session.renewSecretWith(id: key, recipe: .token(TokenRecipe(encoding: .hex)), expiresAt: nil), .updated)
    let export = try session.exportDotenv(project: project, environment: "test")
    try equal(try Dotenv.read(file: export.path).names(), ["API_KEY", "PORT"])
    _ = try session.addSecret(
        project: project, secret: NewSecret(vault: vault, environment: "production", name: "API_KEY", value: "v"))
    let soon = Date(timeIntervalSinceNow: 5 * 86_400)
    let token = try session.addSecret(project: project, secret: NewSecret(
        vault: vault, environment: "production", name: "JETON", value: "v", expiresAt: soon, rotateEveryDays: 90))
    try equal(try session.dueSecrets().first?.item, token)
    try fails(.invalid) {
        try session.addSecret(project: project, secret: NewSecret(
            vault: vault, environment: "production", name: "PASSE", value: "v", expiresAt: .distantPast))
    }
    // Une copie ne double pas la variable : elle est hors du projet.
    let copy = try session.duplicate(id: token)
    guard case .apiSecret(let copied) = try session.item(id: copy).payload else { throw CheckFailed(message: "type") }
    try check(copied.project == nil && copied.environment == "production" && copied.value == "v")
    try equal(try session.environmentSecrets(project: project, environment: "production").count, 2)
    try fails(.refused) { try session.removeEnvironment(project: project, name: "production") }
    try fails(.alreadyExists) { try session.assignSecret(id: key, project: project, environment: "production") }
    let other = try session.createProject(name: "Autre")
    try equal(try session.assignSecret(id: key, project: other, environment: "test"), .updated)
    try equal(try session.environmentSecrets(project: other, environment: "test").map(\.item.id), [key])
    try equal(try session.assignSecret(id: key, project: nil), .updated)
    try equal(try session.assignSecret(id: key, project: project, environment: "test"), .updated)
    try equal(try session.deleteProject(id: project), 6)
}

@Sendable func dashboardAndPrivacy(_ workspace: Workspace) throws {
    let session = try workspace.session()
    let id = try session.add("Forum", Login(username: "ada", password: "azerty", urls: ["http://forum.fr"]))
    try session.logSecretAccess(id: id)
    let report = try session.securityReport()
    let weak = try some(report.findings.first { $0.kind == .weakPassword })
    try equal(weak.subjects, [.item(id)])
    try check(!weak.title.isEmpty && !weak.advice.isEmpty && !report.leaks.isEmpty)
    let score = try some(report.score)
    try equal(Int(score.value) + score.deductions.reduce(0) { $0 + Int($1.points) }, 100)
    try equal(try session.overview().items, [ItemCount(kind: .login, count: 1)])

    // SHA-1 de « azerty ».
    let list = try workspace.write("fuites.txt", "9CF95DACD226DCF43DA376CDB6CBBA7035218921:42\n")
    try equal(try session.checkLeaks(list: list).exposed, [LeakedPassword(item: id, seen: 42)])
    let tracker = OperationTracker(), stopped = OperationTracker()
    try equal(try session.checkLeaks(list: list, tracker: tracker).hashes, 1)
    try equal(tracker.progress().done, tracker.progress().total)
    stopped.cancel()
    try fails(.cancelled) { try session.checkLeaks(list: list, tracker: stopped) }

    let journal = try session.journal(filter: JournalFilter(kinds: [.secretAccessed]))
    try equal(journal.map(\.subject), [id])
    try check(!journal[0].label.isEmpty && journal[0].isRepetition)
    try equal(journalEvents().count, EventKind.allCases.count)
    try check(try session.journalSummary(filter: JournalFilter(), utcOffsetMinutes: 60).total > 0)
    try check(try session.clearJournal() > 0)
    try equal(try session.journal(filter: JournalFilter()).map(\.kind), [.journalCleared])

    let standard = try session.policy()
    try equal(privacyLevel(policy: standard), .standard)
    let maximal = try some(privacyLevels().last).policy
    try check(!policyChangeRequiresAuthentication(current: standard, new: maximal, lastAuthenticatedAt: .now))
    try check(policyChangeRequiresAuthentication(current: maximal, new: standard, lastAuthenticatedAt: .now))
    try session.setPolicy(policy: maximal)
    try equal(try session.policy(), maximal)
    try equal(privacyMissing(policy: standard, level: .standard), [])
    // Gardée hors du coffre, pour quand il est verrouillé.
    try equal(try readPolicy(json: try writePolicy(policy: maximal)), maximal)
    try fails(.invalid) { try readPolicy(json: "[]") }
    try equal(privacySettings().count, PrivacySetting.allCases.count)
    var broken = maximal
    broken.sessionLimit = .max
    try fails(.invalid) { try session.setPolicy(policy: broken) }

    let times = SessionTimes(unlockedAt: .now, lastActivityAt: .now)
    try check(mustLock(policy: maximal, times: times) == nil)
    // L'arrondi d'une date ne la met pas dans le futur : ce serait une horloge qui recule.
    for _ in 0..<2000 {
        let fresh = SessionTimes(unlockedAt: .now, lastActivityAt: .now)
        try check(mustLock(policy: maximal, times: fresh) == nil)
    }
    let old = SessionTimes(unlockedAt: .now.addingTimeInterval(-86_400), lastActivityAt: .now)
    try equal(mustLock(policy: maximal, times: old), .sessionLimit)
    try check(lockDeadline(policy: maximal, times: times) > .now)

    try session.setPreference(preference: .haptics, value: "false")
    try equal(try session.preference(preference: .haptics), "false")
}
