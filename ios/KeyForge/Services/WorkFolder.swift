import Foundation

/// Les fichiers de passage de l'app : une sauvegarde à partager, un fichier choisi à relire. Chiffrés tous,
/// sauf une clé privée que l'on exporte et une photo le temps de la ranger ; effacés dès qu'ils ont servi, au plus tard au lancement suivant.
enum WorkFolder {
    private static var root: URL {
        FileManager.default.temporaryDirectory.appendingPathComponent("KeyForge", isDirectory: true)
    }

    /// Un dossier neuf.
    static func make() throws -> URL {
        let folder = root.appendingPathComponent(UUID().uuidString, isDirectory: true)
        // Illisible appareil verrouillé, sauf pour une app qui l'a déjà ouvert.
        try FileManager.default.createDirectory(
            at: folder, withIntermediateDirectories: true, attributes: [.protectionKey: FileProtectionType.completeUnlessOpen]
        )
        return folder
    }

    /// Une copie d'un fichier choisi par l'utilisateur, hors de portée une fois la feuille d'iOS fermée.
    static func copy(_ file: URL) throws -> URL {
        let isScoped = file.startAccessingSecurityScopedResource()
        defer { if isScoped { file.stopAccessingSecurityScopedResource() } }
        let copy = try make().appendingPathComponent(file.lastPathComponent)
        try FileManager.default.copyItem(at: file, to: copy)
        return copy
    }

    /// Efface un fichier rendu par `copy` ou écrit dans un dossier de `make`, dossier compris.
    static func remove(_ file: URL?) {
        guard let file else { return }
        try? FileManager.default.removeItem(at: file.deletingLastPathComponent())
    }

    /// Efface tout : au lancement, rien de ce qui reste ne sert plus.
    static func clean() {
        try? FileManager.default.removeItem(at: root)
    }
}
