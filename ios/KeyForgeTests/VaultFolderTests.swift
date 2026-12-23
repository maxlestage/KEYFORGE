import XCTest
@testable import KeyForge

/// Le dossier de la base : une base disparue ne passe jamais pour une installation neuve.
final class VaultFolderTests: XCTestCase {
    private var parent = URL(fileURLWithPath: "/")
    private var folder = VaultFolder(url: URL(fileURLWithPath: "/"))
    private let files = FileManager.default

    override func setUpWithError() throws {
        let parent = files.temporaryDirectory.appendingPathComponent("KeyForge-\(UUID().uuidString)", isDirectory: true)
        try files.createDirectory(at: parent, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: parent) }
        self.parent = parent
        folder = VaultFolder(url: parent.appendingPathComponent("KeyForge", isDirectory: true))
    }

    private func createBase() throws {
        try Data([1]).write(to: folder.database)
    }

    func testFromInstallationToErasure() throws {
        XCTAssertEqual(try folder.status(), .new)
        try folder.prepare()
        XCTAssertEqual(try folder.status(), .new, "préparer le dossier ne crée pas de coffre")
        try createBase()
        XCTAssertEqual(try folder.status(), .present)
        try folder.markInstalled()
        try folder.markInstalled()
        try folder.prepare()
        XCTAssertEqual(try folder.status(), .present)
        try folder.erase()
        XCTAssertEqual(try folder.status(), .new)
        XCTAssertEqual(try files.contentsOfDirectory(atPath: parent.path), [])
        try folder.erase()
    }

    func testMissingBase() throws {
        try folder.prepare()
        try createBase()
        try folder.markInstalled()
        try files.removeItem(at: folder.database)
        XCTAssertEqual(try folder.status(), .missing)
        try folder.prepare()
        XCTAssertEqual(try folder.status(), .missing)
        // Même si tout le dossier a disparu.
        try files.removeItem(at: folder.url)
        XCTAssertEqual(try folder.status(), .missing)
    }

    func testFilesWithoutBaseOrMarker() throws {
        try folder.prepare()
        let blobs = folder.url.appendingPathComponent(VaultFolder.blobsName, isDirectory: true)
        try files.createDirectory(at: blobs, withIntermediateDirectories: false)
        XCTAssertEqual(try folder.status(), .new)
        try Data([1]).write(to: blobs.appendingPathComponent("a.kfb"))
        XCTAssertEqual(try folder.status(), .missing)
    }

    /// Arrêté sur un fichier qui résiste, l'effacement laisse la base, sans repère : à recommencer.
    func testInterruptedErasureIsNotAMissingBase() throws {
        try folder.prepare()
        try createBase()
        try folder.markInstalled()
        let blobs = folder.url.appendingPathComponent(VaultFolder.blobsName, isDirectory: true)
        try files.createDirectory(at: blobs, withIntermediateDirectories: false)
        try Data([1]).write(to: blobs.appendingPathComponent("a.kfb"))
        try files.setAttributes([.posixPermissions: 0o500], ofItemAtPath: blobs.path)
        defer { try? files.setAttributes([.posixPermissions: 0o700], ofItemAtPath: blobs.path) }
        try XCTSkipIf(files.isWritableFile(atPath: blobs.path), "Ce compte ignore les permissions.")
        XCTAssertThrowsError(try folder.erase())
        XCTAssertEqual(try folder.status(), .present)
        try files.setAttributes([.posixPermissions: 0o700], ofItemAtPath: blobs.path)
        try folder.erase()
        XCTAssertEqual(try folder.status(), .new)
    }

    /// Ne pas pouvoir lire le dossier n'est pas une installation neuve.
    func testReadErrorIsNotAnAnswer() throws {
        try Data([1]).write(to: folder.url)
        XCTAssertThrowsError(try folder.status())
        XCTAssertThrowsError(try folder.prepare()) { XCTAssertEqual($0 as? VaultFolderError, .notAFolder) }
        XCTAssertEqual(try Data(contentsOf: folder.url), Data([1]))
    }

    func testEverythingIsSecured() throws {
        final class Log: @unchecked Sendable { var names: Set<String> = [] }
        let log = Log()
        folder.secure = { log.names.insert($0.lastPathComponent) }
        try folder.prepare()
        XCTAssertEqual(log.names, ["KeyForge"])
        try createBase()
        try folder.markInstalled()
        XCTAssertEqual(log.names, ["KeyForge", "KeyForge.installed"])
        log.names = []
        try folder.prepare()
        XCTAssertEqual(log.names, ["KeyForge", "KeyForge.installed", "keyforge.redb"])
    }

    func testExcludedFromBackup() throws {
        try folder.prepare()
        try createBase()
        try folder.markInstalled()
        try folder.prepare()
        for url in [folder.url, folder.database, folder.marker] {
            // Une URL neuve : l'ancienne garde en mémoire les valeurs déjà lues.
            let fresh = URL(fileURLWithPath: url.path)
            XCTAssertEqual(try fresh.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)
        }
    }

    func testStandardLocation() throws {
        let folder = try VaultFolder.standard()
        XCTAssertEqual(Array(folder.url.pathComponents.suffix(2)), ["Application Support", "KeyForge"])
        XCTAssertFalse(folder.marker.path.hasPrefix(folder.url.path + "/"))
    }

    // MARK: Mettre de côté

    func testAsideAndBack() throws {
        try folder.prepare()
        try createBase()
        let id = UUID(), note = VaultFolder.AsideNote(date: Date(timeIntervalSince1970: 1_800_000_000), wasReadable: true)
        XCTAssertTrue(try folder.setAside(as: id, note))
        XCTAssertFalse(try folder.setAside(as: id, note), "il n'y a plus rien en place")
        XCTAssertEqual(try folder.status(), .missing)
        XCTAssertEqual(try folder.asideIDs(), [id])
        XCTAssertEqual(folder.asideNote(id), note)

        // Un coffre en place n'est jamais écrasé.
        try folder.prepare()
        try createBase()
        XCTAssertThrowsError(try folder.bringBack(id))
        XCTAssertEqual(try folder.asideIDs(), [id])
        try files.removeItem(at: folder.url)
        try folder.bringBack(id)
        XCTAssertEqual(try folder.status(), .present)
        XCTAssertEqual(try folder.asideIDs(), [])
        XCTAssertEqual(try files.contentsOfDirectory(atPath: folder.url.path), [VaultFolder.databaseName])
    }

    /// Une copie de travail ne reste pas, même après une app tuée, et n'est pas prise pour un coffre.
    func testCopiesGoAway() throws {
        try folder.prepare()
        try createBase()
        let id = UUID()
        try folder.setAside(as: id)
        var seen: URL?
        try folder.withCopy(of: id) { copy in
            seen = copy
            XCTAssertTrue(files.fileExists(atPath: copy.appendingPathComponent(VaultFolder.databaseName).path))
            XCTAssertEqual(try folder.asideIDs(), [id])
        }
        let copy = try XCTUnwrap(seen)
        XCTAssertFalse(files.fileExists(atPath: copy.path))
        try files.createDirectory(at: copy, withIntermediateDirectories: true)
        try folder.sweepCopies()
        XCTAssertFalse(files.fileExists(atPath: copy.path))
        XCTAssertEqual(try folder.asideIDs(), [id])
    }

    // MARK: Dossier de travail

    /// Au lancement, plus rien ne reste de ce qu'une app tuée a laissé, sauvegarde inachevée comprise.
    func testWorkFolderIsEmptiedAtLaunch() throws {
        let root = parent.appendingPathComponent("Travail", isDirectory: true)
        for name in ["un", "deux"] {
            let folder = root.appendingPathComponent(name, isDirectory: true)
            try files.createDirectory(at: folder, withIntermediateDirectories: true)
            try Data([1]).write(to: folder.appendingPathComponent("KeyForge.keyforge"))
            try Data("KEYFORGE-BACKUP\n".utf8).write(to: folder.appendingPathComponent(".\(UUID().uuidString.lowercased()).tmp"))
        }
        WorkFolder.clean(root)
        XCTAssertFalse(files.fileExists(atPath: root.path))
        WorkFolder.clean(root)
    }
}
