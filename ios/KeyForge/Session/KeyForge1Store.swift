import Foundation

/// Ce que KeyForge 1 a rangé : son coffre, sa clé, son identité, sa copie d'iCloud, ses réglages.
/// Lu pour la reprise, effacé ensuite, jamais écrit.
///
/// Une lecture impossible est une erreur, jamais une absence : la reprise s'arrête alors avant
/// d'avoir rien écrit.
struct KeyForge1Store: @unchecked Sendable {
    /// `vault` : le coffre, scellé ou en clair.
    var vault: any KeychainAccess = KeychainItems(service: "com.maxlestage.KeyForge.vault")
    /// `brocolis` : la clé telle quelle ; `enclave` : enveloppée par la Secure Enclave.
    var keys: any KeychainAccess = KeychainItems(service: "com.maxlestage.KeyForge.vault-key")
    var identity: any KeychainAccess = KeychainItems(service: "com.maxlestage.KeyForge.identity")
    var cloud = LegacyCloudVault()
    /// Les réglages que KeyForge 1 partageait par iCloud.
    var cloudSettings: any KeychainAccess = KeychainItems.synchronizable(
        service: "com.maxlestage.KeyForge.settings", group: .standard
    )
    var defaults = UserDefaults.standard

    static let vaultAccount = "vault"
    static let plainKeyAccount = "brocolis"
    static let wrappedKeyAccount = "enclave"
    static let identityAccount = "device"

    /// Les réglages repris, sous leurs noms de `UserDefaults`.
    static let settingNames = [
        "settings.clipboardExpiry", "settings.haptics", "settings.defaultMode",
        "generator.passwordOptions", "generator.passphraseOptions", "generator.pinOptions",
        "generator.gibberishOptions",
    ]

    // MARK: État

    /// Ce qui est là, réglages non compris : ils n'annoncent pas un coffre.
    func parts() throws -> OldParts {
        var parts: OldParts = []
        if try vault.read(Self.vaultAccount) != nil { parts.insert(.vault) }
        if try identity.read(Self.identityAccount) != nil { parts.insert(.identity) }
        if try !cloud.sources().isAbsent { parts.insert(.cloud) }
        return parts
    }

    /// Vrai si lire l'ancien coffre demande de s'authentifier.
    func needsAuthentication() throws -> Bool {
        try vault.read(Self.vaultAccount) != nil
            && keys.read(Self.plainKeyAccount) == nil
            && keys.read(Self.wrappedKeyAccount) != nil
    }

    // MARK: Lire

    /// Toutes les sources demandées. `protector` : nécessaire si `needsAuthentication()`.
    func read(_ parts: OldParts, with protector: (any KeyProtector)?) throws -> KeyForge1Sources {
        var sources = KeyForge1Sources()
        if parts.contains(.identity) {
            sources.identity = try identity.read(Self.identityAccount).map { SecretBytes($0) }
        }
        let shared = try cloud.sources()
        if parts.contains(.vault), let data = try vault.read(Self.vaultAccount) {
            sources.vault = SecretBytes(data)
            sources.key = try key(with: protector).map { SecretBytes(Data($0)) }
            // Tué en rejoignant iCloud, KeyForge 1 a pu laisser ce coffre sous la clé commune.
            if let common = shared.key, common.count == CloudSync.keyLength {
                sources.cloudKey = SecretBytes(Data(common))
            }
        }
        if parts.contains(.cloud) {
            sources.cloudVault = shared.vault.map { SecretBytes($0) }
            sources.cloudKey = shared.key.map { SecretBytes(Data($0)) }
        }
        if parts.contains(.settings) {
            // Sans la clé d'iCloud, KeyForge 1 ne regardait que les réglages de l'appareil.
            sources.settings = try settings(shared: shared.key == nil ? nil : cloudSettings.read("icloud"))
        }
        return sources
    }

    private func key(with protector: (any KeyProtector)?) throws -> [UInt8]? {
        if let plain = try keys.read(Self.plainKeyAccount) { return [UInt8](plain) }
        guard let wrapped = try keys.read(Self.wrappedKeyAccount) else { return nil }
        guard let protector else { throw KeyRingError.authenticationRequired }
        return try protector.unwrap(wrapped)
    }

    /// Un objet JSON. `nil` : aucun réglage n'a jamais été touché.
    private func settings(shared: Data?) throws -> String? {
        struct Snapshot: Decodable {
            var changedAt: Date
            var values: [String: Data]
        }
        var values: [String: Any] = [:]
        for name in Self.settingNames { values[name] = defaults.object(forKey: name) }
        if let shared, let snapshot = try? JSONDecoder().decode(Snapshot.self, from: shared),
           snapshot.changedAt > defaults.object(forKey: "settings.changedAt") as? Date ?? .distantPast {
            for name in Self.settingNames {
                guard let data = snapshot.values[name] else { continue }
                values[name] = try? PropertyListSerialization.propertyList(from: data, options: [], format: nil)
            }
        }
        // Les options du générateur sont du JSON en octets : le cœur les garde en texte.
        let object = values.mapValues { value in
            (value as? Data).map { String(decoding: $0, as: UTF8.self) } ?? value
        }
        guard !object.isEmpty, JSONSerialization.isValidJSONObject(object) else { return nil }
        return String(decoding: try JSONSerialization.data(withJSONObject: object, options: .sortedKeys), as: UTF8.self)
    }

    // MARK: Effacer

    /// Efface ce qui n'est que sur cet appareil : à n'appeler qu'une fois le nouveau coffre rouvert
    /// lors d'un autre lancement, et relu. Le coffre part avant sa clé : interrompu, il ne reste
    /// jamais un coffre sans clé.
    func eraseLocal(_ parts: OldParts = .local) throws {
        if parts.contains(.vault) {
            try vault.delete(Self.vaultAccount)
            try keys.delete(Self.plainKeyAccount)
            try keys.delete(Self.wrappedKeyAccount)
        }
        if parts.contains(.identity) { try identity.delete(Self.identityAccount) }
    }

    /// Efface la copie d'iCloud pour tout le compte, à la demande de l'utilisateur, quand tous ses
    /// appareils sont à jour.
    func eraseCloud() throws {
        try cloud.erase()
        try cloudSettings.delete("icloud")
    }
}
