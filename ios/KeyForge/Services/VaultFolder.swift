import Foundation

// Le dossier de la base (contrat, § 12) : `Application Support/KeyForge`, exclu des sauvegardes
// d'iOS, sous la protection `complete`. Le cœur y crée `keyforge.redb`, `blobs/` et `staging/`,
// qui héritent des deux.
//
// Un repère, à côté du dossier et non dedans, dit qu'un coffre a existé dans cette installation.
// Il part avec l'app, comme la base, alors que les clés du trousseau survivent.

enum VaultFolderError: LocalizedError, Equatable {
    case notAFolder

    var errorDescription: String? {
        switch self {
        case .notAFolder: "L'emplacement du coffre est occupé par un fichier."
        }
    }
}

struct VaultFolder: Sendable {
    enum Status: Equatable, Sendable {
        /// Jamais de coffre dans cette installation. S'il y a pourtant des clés dans le trousseau,
        /// l'app a été réinstallée : leur base est partie avec elle.
        case new
        /// La base est là (le cœur dira si elle s'ouvre).
        case present
        /// Il y avait un coffre, la base a disparu. Ne rien recréer sans l'accord de
        /// l'utilisateur : proposer une sauvegarde.
        case missing
    }

    static let databaseName = "keyforge.redb"
    static let blobsName = "blobs"
    static let stagingName = "staging"

    /// Le dossier à passer au cœur.
    let url: URL
    /// Exclut des sauvegardes et protège un fichier ou un dossier. Remplacée dans les tests.
    var secure: @Sendable (URL) throws -> Void = VaultFolder.excludeAndProtect

    var database: URL { url.appendingPathComponent(Self.databaseName, isDirectory: false) }

    private var blobs: URL { url.appendingPathComponent(Self.blobsName, isDirectory: true) }

    /// Le repère, hors du dossier : disparaître avec la base le rendrait inutile.
    var marker: URL {
        url.deletingLastPathComponent().appendingPathComponent(url.lastPathComponent + ".installed", isDirectory: false)
    }

    /// Le dossier de l'app. Crée `Application Support`, qui n'existe pas dans une app neuve.
    static func standard() throws -> VaultFolder {
        let support = try FileManager.default.url(
            for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        )
        return VaultFolder(url: support.appendingPathComponent("KeyForge", isDirectory: true))
    }

    /// Ce que contient le disque. Une erreur de lecture est rendue telle quelle : elle ne veut pas
    /// dire que la base a disparu, ni que l'installation est neuve.
    func status() throws -> Status {
        if try Self.type(of: database) != nil { return .present }
        if try Self.type(of: marker) != nil { return .missing }
        // Des fichiers chiffrés sans base ni repère : il y a bien eu un coffre.
        if try Self.type(of: blobs) == .typeDirectory,
           try !FileManager.default.contentsOfDirectory(atPath: blobs.path).isEmpty {
            return .missing
        }
        return .new
    }

    /// Crée le dossier s'il manque, et remet l'exclusion et la protection sur ce qui existe. À
    /// appeler avant chaque ouverture, et après `status()`. Ne crée jamais la base.
    func prepare() throws {
        switch try Self.type(of: url) {
        case .typeDirectory?: break
        case nil: try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        default: throw VaultFolderError.notAFolder
        }
        try secure(url)
        for name in try FileManager.default.contentsOfDirectory(atPath: url.path) {
            try secure(url.appendingPathComponent(name))
        }
        if try Self.type(of: marker) != nil { try secure(marker) }
    }

    /// Pose le repère : à appeler dès que le cœur a créé la base, et à chaque ouverture réussie.
    func markInstalled() throws {
        guard try Self.type(of: marker) == nil else { return }
        try Data("1\n".utf8).write(to: marker, options: .atomic)
        try secure(marker)
    }

    // MARK: Copies en clair

    /// Efface les copies de travail en clair (`staging/export-*`) laissées par une app tuée, dans ce coffre et
    /// dans ceux qui sont mis de côté. Coffre fermé seulement : ouvert, elles servent. Une copie qui résiste ne
    /// garde pas les autres.
    func sweepExports() throws {
        var failure: (any Error)?
        for folder in [url] + (try aside()) {
            let staging = folder.appendingPathComponent(Self.stagingName, isDirectory: true)
            guard try Self.type(of: staging) == .typeDirectory else { continue }
            for name in try FileManager.default.contentsOfDirectory(atPath: staging.path) where name.hasPrefix("export-") {
                do {
                    try FileManager.default.removeItem(at: staging.appendingPathComponent(name))
                } catch {
                    failure = failure ?? error
                }
            }
        }
        if let failure { throw failure }
    }

    // MARK: Mettre de côté

    /// Ce que KeyForge note en mettant un coffre de côté, dans son dossier. Sans secret.
    struct AsideNote: Codable, Equatable, Sendable {
        var date: Date
        /// Vrai si ce coffre s'ouvrait : l'utilisateur est revenu à un autre.
        var wasReadable: Bool
    }

    /// Met de côté le coffre en place, sous ce nom, avant qu'un autre ne le remplace à la demande de
    /// l'utilisateur. Rien n'est effacé. Le repère est posé d'abord : interrompu, le lancement suivant
    /// annonce une base disparue, pas une installation neuve. Faux : il n'y avait rien à mettre de côté.
    @discardableResult
    func setAside(as id: UUID = UUID(), _ note: AsideNote? = nil) throws -> Bool {
        try markInstalled()
        guard try Self.type(of: url) != nil,
              try !FileManager.default.contentsOfDirectory(atPath: url.path).isEmpty
        else { return false }
        // Au mieux : sans cette note, l'écran dit seulement moins de choses.
        if let note, let data = try? JSONEncoder().encode(note) {
            try? data.write(to: url.appendingPathComponent(Self.noteName), options: .atomic)
        }
        try FileManager.default.moveItem(at: url, to: aside(id))
        return true
    }

    /// Les coffres mis de côté.
    func aside() throws -> [URL] { try asideIDs().map(aside) }

    /// Leurs noms, triés.
    func asideIDs() throws -> [UUID] {
        guard try Self.type(of: parent) != nil else { return [] }
        let mark = url.lastPathComponent + Self.asideMark
        return try FileManager.default.contentsOfDirectory(atPath: parent.path)
            .filter { $0.hasPrefix(mark) }.sorted()
            .compactMap { UUID(uuidString: String($0.dropFirst(mark.count))) }
    }

    /// Le dossier de ce coffre mis de côté, qu'il existe ou non.
    func aside(_ id: UUID) -> URL {
        parent.appendingPathComponent(url.lastPathComponent + Self.asideMark + id.uuidString, isDirectory: true)
    }

    /// La note laissée en le mettant de côté. `nil` : il n'en a pas.
    func asideNote(_ id: UUID) -> AsideNote? {
        (try? Data(contentsOf: aside(id).appendingPathComponent(Self.noteName)))
            .flatMap { try? JSONDecoder().decode(AsideNote.self, from: $0) }
    }

    /// Remet ce coffre en place. L'emplacement doit être libre : `setAside` d'abord.
    func bringBack(_ id: UUID) throws {
        if try Self.type(of: url) != nil {
            // Un dossier vide ne garde rien ; un autre fait échouer le déplacement, sans rien toucher.
            guard try FileManager.default.contentsOfDirectory(atPath: url.path).isEmpty else {
                throw CocoaError(.fileWriteFileExists)
            }
            try FileManager.default.removeItem(at: url)
        }
        try FileManager.default.moveItem(at: aside(id), to: url)
        try? FileManager.default.removeItem(at: url.appendingPathComponent(Self.noteName))
    }

    /// Efface les coffres mis de côté, à la demande de l'utilisateur.
    func eraseAside() throws {
        for id in try asideIDs() { try eraseAside(id) }
    }

    /// Efface celui-ci, à la demande de l'utilisateur.
    func eraseAside(_ id: UUID) throws {
        let url = aside(id)
        if try Self.type(of: url) != nil { try FileManager.default.removeItem(at: url) }
    }

    private static let asideMark = ".aside-"
    private static let noteName = "mis-de-cote.json"

    private var parent: URL { url.deletingLastPathComponent() }

    // MARK: Regarder un coffre mis de côté

    /// Copie la base d'un coffre mis de côté dans un dossier à part, le temps de `body` : l'ouvrir pour
    /// regarder y écrit (le journal, la corbeille échue), et ne doit rien changer à l'original.
    func withCopy<T>(of id: UUID, _ body: (URL) throws -> T) throws -> T {
        try? sweepCopies()
        let copy = parent.appendingPathComponent(url.lastPathComponent + Self.copyMark + UUID().uuidString, isDirectory: true)
        defer { try? FileManager.default.removeItem(at: copy) }
        try FileManager.default.createDirectory(at: copy, withIntermediateDirectories: false)
        try secure(copy)
        let database = copy.appendingPathComponent(Self.databaseName, isDirectory: false)
        try FileManager.default.copyItem(at: aside(id).appendingPathComponent(Self.databaseName), to: database)
        try secure(database)
        return try body(copy)
    }

    /// Efface les copies laissées par une app tuée : l'original est toujours de côté.
    func sweepCopies() throws {
        guard try Self.type(of: parent) != nil else { return }
        for name in try FileManager.default.contentsOfDirectory(atPath: parent.path)
        where name.hasPrefix(url.lastPathComponent + Self.copyMark) {
            try FileManager.default.removeItem(at: parent.appendingPathComponent(name))
        }
    }

    private static let copyMark = ".apercu-"

    /// La place prise par un dossier, et la date de sa base. Au mieux.
    static func measure(_ folder: URL) -> (size: UInt64, changedAt: Date?) {
        let files = FileManager.default.enumerator(at: folder, includingPropertiesForKeys: [.fileSizeKey])
        var size: UInt64 = 0
        while let file = files?.nextObject() as? URL {
            size += UInt64(max((try? file.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0, 0))
        }
        let database = folder.appendingPathComponent(databaseName).path
        let attributes = try? FileManager.default.attributesOfItem(atPath: database)
        return (size, attributes?[.modificationDate] as? Date)
    }

    // MARK: Effacer

    /// Efface la base, les fichiers et le repère, à la demande de l'utilisateur. Le repère d'abord,
    /// puis les fichiers, la base en dernier : un effacement interrompu ne doit pas passer pour une
    /// base disparue. Les clés (`KeyRing`) s'effacent ensuite.
    func erase() throws {
        for target in [marker, blobs, url] where try Self.type(of: target) != nil {
            try FileManager.default.removeItem(at: target)
        }
    }

    /// `nil` seulement si rien ne porte ce nom. Marche aussi pour un fichier que la protection
    /// rend illisible.
    private static func type(of url: URL) throws -> FileAttributeType? {
        do {
            let attributes = try FileManager.default.attributesOfItem(atPath: url.path)
            return attributes[.type] as? FileAttributeType ?? .typeUnknown
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile || error.code == .fileNoSuchFile {
            return nil
        }
    }

    @Sendable
    private static func excludeAndProtect(_ url: URL) throws {
        var url = url
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try url.setResourceValues(values)
        try FileManager.default.setAttributes([.protectionKey: FileProtectionType.complete], ofItemAtPath: url.path)
    }
}
