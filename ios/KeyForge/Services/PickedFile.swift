import CoreTransferable
import Foundation
import UniformTypeIdentifiers

/// Un fichier choisi dans Fichiers ou dans Photos. Le cœur le lit à son adresse, par morceaux : il
/// n'entre jamais entier en mémoire.
struct PickedFile: Sendable {
    let url: URL
    /// Une copie faite pour l'occasion (une photo), à effacer aussitôt lue.
    var isCopy = false

    var name: String { url.lastPathComponent }

    var mime: String {
        UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
    }

    /// Attend que le fichier soit sur cet appareil : iCloud Drive a pu ne garder que son nom. Hors du
    /// fil principal.
    func download() throws {
        try access { url in
            var failure: NSError?
            NSFileCoordinator().coordinate(readingItemAt: url, options: [], error: &failure) { _ in }
            if let failure { throw failure }
        }
    }

    /// Donne accès au fichier le temps de `body`.
    func access<T>(_ body: (URL) throws -> T) rethrows -> T {
        let isScoped = url.startAccessingSecurityScopedResource()
        defer { if isScoped { url.stopAccessingSecurityScopedResource() } }
        return try body(url)
    }

    /// Un petit fichier de texte ou de clé. `limit` : au-delà, il est refusé sans être lu.
    func data(limit: Int = 1 << 20) throws -> Data {
        try download()
        return try access { url in
            let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
            guard size <= limit else { throw PickedFileError.tooLarge }
            return try Data(contentsOf: url)
        }
    }

    func discard() {
        if isCopy { WorkFolder.remove(url) }
    }
}

enum PickedFileError: LocalizedError {
    case tooLarge

    var errorDescription: String? { "Ce fichier est trop grand pour être une clé ou un certificat." }
}

/// Une photo ou une vidéo : Photos n'en prête le fichier que le temps de le copier.
struct PickedPhoto: Transferable, Sendable {
    let file: PickedFile

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .movie, importing: { try take($0) })
        FileRepresentation(importedContentType: .image, importing: { try take($0) })
    }

    private static func take(_ received: ReceivedTransferredFile) throws -> PickedPhoto {
        PickedPhoto(file: PickedFile(url: try WorkFolder.copy(received.file), isCopy: true))
    }
}
