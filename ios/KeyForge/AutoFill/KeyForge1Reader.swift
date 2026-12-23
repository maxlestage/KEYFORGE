import Foundation

/// Le coffre de KeyForge 1, pour qui n'a pas encore ouvert l'app depuis la mise à jour : le
/// remplissage continue, en lecture seule.
///
/// Le cœur ne reprend cet ancien format que dans une base. L'extension lui en donne une à elle, vide,
/// dans son dossier temporaire, sous des clés tirées au hasard et jamais rangées ; elle en tire un
/// instantané, puis l'efface. Laissée là par une extension tuée, elle est illisible. Rien de
/// KeyForge 1 n'est modifié.
struct KeyForge1Reader: @unchecked Sendable {
    /// `vault` : le coffre, scellé ou en clair.
    var vault: any KeychainAccess = KeychainItems(service: "com.maxlestage.KeyForge.vault")
    /// `brocolis` : la clé telle quelle ; `enclave` : enveloppée par la Secure Enclave.
    var keys: any KeychainAccess = KeychainItems(service: "com.maxlestage.KeyForge.vault-key")
    var cloud = LegacyCloudVault()
    var workspace = FileManager.default.temporaryDirectory

    private static let prefix = "KeyForge1-"

    func needsAuthentication() throws -> Bool {
        try vault.read("vault") != nil && keys.read("brocolis") == nil && keys.read("enclave") != nil
    }

    /// `nil` : KeyForge 1 n'a rien laissé.
    func open(with protector: (any KeyProtector)?) throws -> AutofillReader? {
        let device = try deviceSources(with: protector), shared = try cloudSources()
        // Les deux ensemble, comme le faisait KeyForge 1. L'une illisible, l'autre suffit à remplir :
        // l'app le dira et fera choisir.
        var tries: [KeyForge1Sources] = []
        if var both = device, let shared {
            (both.cloudVault, both.cloudKey) = (shared.cloudVault, shared.cloudKey)
            tries.append(both)
        }
        tries += [device, shared].compactMap { $0 }
        guard let last = tries.popLast() else { return nil }
        for sources in tries {
            if let reader = try? read(sources) { return reader }
        }
        return try read(last)
    }

    private func read(_ sources: KeyForge1Sources) throws -> AutofillReader {
        let files = FileManager.default
        for name in (try? files.contentsOfDirectory(atPath: workspace.path)) ?? [] where name.hasPrefix(Self.prefix) {
            try? files.removeItem(at: workspace.appendingPathComponent(name))
        }
        let folder = workspace.appendingPathComponent(Self.prefix + UUID().uuidString, isDirectory: true)
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? files.removeItem(at: folder) }
        let keys = generateSessionKeys()
        let session = try KeyForgeSession.create(directory: folder, keys: keys)
        defer { _ = try? session.lock() }
        _ = try session.migrateKeyforge1(sources: sources)
        return try AutofillReader.open(key: keys.autofill, snapshot: session.autofillSnapshot(), deposits: [])
    }

    private func deviceSources(with protector: (any KeyProtector)?) throws -> KeyForge1Sources? {
        guard let data = try vault.read("vault") else { return nil }
        var key = try keys.read("brocolis")
        if key == nil, let wrapped = try keys.read("enclave") {
            guard let protector else { throw KeyRingError.authenticationRequired }
            key = Data(try protector.unwrap(wrapped))
        }
        return KeyForge1Sources(vault: SecretBytes(data), key: key.map { SecretBytes($0) })
    }

    private func cloudSources() throws -> KeyForge1Sources? {
        let sources = try cloud.sources()
        guard let vault = sources.vault, let key = sources.key else { return nil }
        return KeyForge1Sources(cloudVault: SecretBytes(vault), cloudKey: SecretBytes(Data(key)))
    }
}
