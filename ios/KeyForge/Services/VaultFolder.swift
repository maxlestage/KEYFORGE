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

    // MARK: Mettre de côté

    /// Met de côté un coffre qui ne s'ouvre pas, avant d'en créer un autre à la demande de
    /// l'utilisateur. Rien n'est effacé. Le repère est posé d'abord : interrompu, le lancement
    /// suivant annonce une base disparue, pas une installation neuve.
    func setAside() throws {
        try markInstalled()
        guard try Self.type(of: url) != nil,
              try !FileManager.default.contentsOfDirectory(atPath: url.path).isEmpty
        else { return }
        let aside = url.lastPathComponent + Self.asideMark + UUID().uuidString
        try FileManager.default.moveItem(at: url, to: parent.appendingPathComponent(aside, isDirectory: true))
    }

    /// Les coffres mis de côté.
    func aside() throws -> [URL] {
        guard try Self.type(of: parent) != nil else { return [] }
        return try FileManager.default.contentsOfDirectory(atPath: parent.path)
            .filter { $0.hasPrefix(url.lastPathComponent + Self.asideMark) }
            .sorted()
            .map { parent.appendingPathComponent($0, isDirectory: true) }
    }

    /// Efface les coffres mis de côté, à la demande de l'utilisateur.
    func eraseAside() throws {
        for url in try aside() { try FileManager.default.removeItem(at: url) }
    }

    private static let asideMark = ".aside-"

    private var parent: URL { url.deletingLastPathComponent() }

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
