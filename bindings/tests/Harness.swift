// De quoi vérifier sans XCTest, absent de certaines installations de Swift sous Linux.

import Foundation

struct CheckFailed: Error {
    let message: String
}

/// Un dossier de travail par essai, effacé à la fin.
struct Workspace: Sendable {
    let folder: URL

    init() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("keyforge-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    func file(_ name: String) -> URL { folder.appendingPathComponent(name) }

    func write(_ name: String, _ text: String) throws -> URL {
        try Data(text.utf8).write(to: file(name))
        return file(name)
    }

    /// Une session neuve, dans son dossier.
    func session(_ name: String = "coffre") throws -> KeyForgeSession {
        try KeyForgeSession.create(directory: file(name), keys: generateSessionKeys())
    }
}

@MainActor private var failures = 0

/// Écrit tout de suite, pour que rien ne se perde si le programme s'arrête net.
private func say(_ line: String) {
    FileHandle.standardOutput.write(Data((line + "\n").utf8))
}

@MainActor
func run(_ name: String, _ body: @Sendable (Workspace) async throws -> Void) async {
    do {
        let workspace = try Workspace()
        defer { try? FileManager.default.removeItem(at: workspace.folder) }
        try await body(workspace)
        say("  ok     \(name)")
    } catch let failure as CheckFailed {
        failures += 1
        say("  ÉCHEC  \(name) : \(failure.message)")
    } catch {
        failures += 1
        say("  ÉCHEC  \(name) : \(error.localizedDescription) (\(error))")
    }
}

@MainActor
func finish() -> Never {
    say(failures == 0 ? "Pont Swift : tout est bon." : "Pont Swift : \(failures) échec(s).")
    exit(failures == 0 ? 0 : 1)
}

func check(_ condition: Bool, _ what: String = "", line: UInt = #line, file: String = #fileID) throws {
    if !condition { throw CheckFailed(message: "\(file):\(line) \(what)") }
}

func equal<T: Equatable>(_ left: T, _ right: T, line: UInt = #line, file: String = #fileID) throws {
    if left != right { throw CheckFailed(message: "\(file):\(line) \(left) ≠ \(right)") }
}

func some<T>(_ value: T?, line: UInt = #line, file: String = #fileID) throws -> T {
    guard let value else { throw CheckFailed(message: "\(file):\(line) valeur absente") }
    return value
}

/// L'appel échoue, avec ce code.
func fails<T>(
    _ code: ErrorCode, line: UInt = #line, file: String = #fileID, _ body: () throws -> T
) throws {
    do {
        _ = try body()
    } catch let error as KeyForgeError {
        try equal(error.code, code, line: line, file: file)
        try check(!error.message.isEmpty, "message vide", line: line, file: file)
        return
    }
    throw CheckFailed(message: "\(file):\(line) aucune erreur au lieu de \(code)")
}

extension KeyForgeSession {
    func home() throws -> UUID { try vaults()[0].id }

    func active(_ text: String = "") throws -> [ItemSummary] {
        try items(query: ItemQuery(filter: ItemFilter(state: .active), sort: .title, text: text))
    }

    /// Enregistre un identifiant ; rend celui de l'entrée.
    @discardableResult
    func add(_ title: String, _ login: Login) throws -> UUID {
        let item = newItem(vault: try home(), title: title, payload: .login(login))
        try equal(try saveItem(item: item), .created)
        return item.id
    }

    func login(_ id: UUID) throws -> Login {
        guard case .login(let login) = try item(id: id).payload else {
            throw CheckFailed(message: "pas un identifiant")
        }
        return login
    }
}
