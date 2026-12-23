import Foundation
import LocalAuthentication

/// Le coffre dans le trousseau, scellé par Brocolis 🥦 (`VaultSeal`) : partagé par l'app
/// et l'extension de remplissage automatique, et, si la synchronisation est active, par
/// tous les appareils du compte Apple.
///
/// Sur cet appareil, dans le groupe partagé, jamais restaurés ailleurs
/// (`WhenUnlockedThisDeviceOnly`) :
/// - le coffre scellé, `[[BROCOLIS:v4:…]]` ;
/// - sa clé de 256 bits, tirée du hasard de Brocolis à la première écriture, sous l'une
///   de ces deux formes :
///   - **enclave** : enveloppée pour une clé de la Secure Enclave, que la puce ne libère
///     qu'après Face ID, Touch ID ou le code (`VaultEnclave`) ;
///   - **brocolis** : telle quelle (synchronisation active, appareil sans code,
///     verrouillage biométrique coupé, simulateur).
///
/// Dans le **trousseau iCloud** (synchronisé, chiffré de bout en bout par Apple), quand
/// la synchronisation est active :
/// - la clé du coffre, la même pour tous les appareils ;
/// - le coffre scellé par cette clé, fusionné avec celui de chaque appareil à chaque
///   ouverture et à chaque écriture (`VaultMerge`).
///
/// La synchronisation est active pour tout le compte dès que la clé iCloud existe : un
/// autre appareil la trouve à l'ouverture suivante, verse ses entrées dans le coffre
/// iCloud et adopte la clé commune (gardée aussi sur l'appareil, pour que le coffre reste
/// lisible si la synchronisation est coupée ailleurs).
struct BrocolisVault {
    var vault = KeychainStore()
    var key = KeychainStore(service: "com.maxlestage.KeyForge.vault-key", account: "brocolis")
    var enclave = KeychainStore(service: "com.maxlestage.KeyForge.vault-key", account: "enclave")
    /// Faux dans les tests seulement : une clé d'enclave utilisable sans authentification.
    var enclaveUserPresence = true
    var syncVault = KeychainStore(service: "com.maxlestage.KeyForge.vault", account: "icloud", synchronizable: true)
    var syncKey = KeychainStore(service: "com.maxlestage.KeyForge.vault-key", account: "icloud", synchronizable: true)

    /// Le coffre ouvert : son contenu et la clé qui l'a ouvert (en mémoire seulement).
    struct Opened: Equatable {
        var contents: VaultContents
        var key: [UInt8]?
        var items: [VaultItem] { contents.items }
    }

    /// Vrai si le coffre rangé est scellé par Brocolis (faux s'il est vide ou en clair).
    func isSealed() -> Bool {
        guard let data = try? vault.load() else { return false }
        return VaultSeal.isSealed(data)
    }

    /// Vrai si la clé du coffre n'existe plus qu'enveloppée par la Secure Enclave :
    /// l'ouvrir demande alors une authentification.
    func isEnclaveProtected() -> Bool {
        (try? key.load()) == nil && (try? enclave.load()) != nil
    }

    /// Vrai si une clé telle quelle attend d'être confiée à la Secure Enclave.
    func hasPlainKey() -> Bool {
        (try? key.load()) != nil
    }

    /// Vrai si la synchronisation iCloud est active pour le compte (la clé commune est
    /// dans le trousseau iCloud).
    func isSyncEnabled() -> Bool {
        (try? syncKey.load()) != nil
    }

    /// La clé de cet appareil : telle quelle si elle existe, sinon rendue par la Secure
    /// Enclave (`context` déjà authentifié), sinon `nil`.
    func storedKey(context: LAContext?) throws -> [UInt8]? {
        if let plain = try key.load() { return [UInt8](plain) }
        guard let data = try enclave.load() else { return nil }
        guard let record = try? JSONDecoder().decode(VaultEnclaveRecord.self, from: data) else {
            throw VaultEnclaveError.format
        }
        guard let context else { throw VaultEnclaveError.refused }
        return try VaultEnclave.reveal(record, context: context)
    }

    // MARK: Ouvrir

    /// Le coffre de cet appareil, fusionné avec celui d'iCloud quand la synchronisation
    /// est active (et cet appareil rallié à la clé commune s'il ne l'était pas encore).
    func open(context: LAContext?) throws -> Opened {
        let local = try openLocal(context: context)
        guard let common = try syncKey.load().map({ [UInt8]($0) }) else { return local }
        return try commit(local.contents, isStored: true, key: common, previousKey: local.key)
    }

    /// Le coffre de cet appareil seulement.
    private func openLocal(context: LAContext?) throws -> Opened {
        guard let data = try vault.load() else {
            return Opened(contents: VaultContents(), key: try? storedKey(context: context))
        }
        guard VaultSeal.isSealed(data) else {
            return Opened(contents: try VaultSeal.openContents(data, key: nil, crypto: AppleCrypto.self), key: nil)
        }
        let secret = try storedKey(context: context)
        do {
            return Opened(contents: try VaultSeal.openContents(data, key: secret, crypto: AppleCrypto.self), key: secret)
        } catch {
            // Un ralliement interrompu : le coffre est déjà scellé par la clé commune.
            if let common = try syncKey.load().map({ [UInt8]($0) }), common != secret,
               let contents = try? VaultSeal.openContents(data, key: common, crypto: AppleCrypto.self) {
                return Opened(contents: contents, key: common)
            }
            throw error
        }
    }

    // MARK: Écrire

    /// Scelle et range les entrées (sans suppressions à transmettre). Renvoie la clé.
    @discardableResult
    func save(_ items: [VaultItem], key known: [UInt8]? = nil, context: LAContext? = nil) throws -> [UInt8] {
        try save(VaultContents(items: items), key: known, context: context).key ?? []
    }

    /// Scelle et range le contenu avec `known` (la clé du coffre ouvert), sinon la clé
    /// rangée. Avec la synchronisation, le contenu est d'abord fusionné avec celui
    /// d'iCloud : le résultat renvoyé est ce qui est désormais rangé. Une clé neuve
    /// n'est créée que s'il n'en existe aucune et que le coffre rangé n'est pas déjà
    /// scellé (sinon, elle le rendrait illisible).
    @discardableResult
    func save(_ contents: VaultContents, key known: [UInt8]? = nil, context: LAContext? = nil) throws -> Opened {
        if let common = try syncKey.load().map({ [UInt8]($0) }) {
            return try commit(contents, key: common, previousKey: known)
        }
        let secret: [UInt8]
        if let known {
            secret = known
        } else if let stored = try storedKey(context: context) {
            secret = stored
        } else {
            if let data = try vault.load(), VaultSeal.isSealed(data) { throw VaultSealError.missingKey }
            secret = BrocolisHasard.bytes(32)
            try key.save(Data(secret))
        }
        try vault.save(VaultSeal.seal(contents, key: secret, crypto: AppleCrypto.self))
        return Opened(contents: contents, key: secret)
    }

    /// Fusionne `contents` avec le coffre d'iCloud, puis range le résultat des deux côtés
    /// sous la clé commune. Si cet appareil avait sa propre clé, le coffre est d'abord
    /// rescellé et relu sous la clé commune ; l'ancienne clé n'est effacée qu'ensuite.
    /// `isStored` : `contents` vient d'être lu dans le coffre de cet appareil. Sinon, c'est un
    /// changement à y ranger, même si la fusion avec iCloud n'y ajoute rien.
    private func commit(
        _ contents: VaultContents, isStored: Bool = false, key common: [UInt8], previousKey: [UInt8]?
    ) throws -> Opened {
        var remote = VaultContents()
        if let data = try syncVault.load() {
            remote = try VaultSeal.openContents(data, key: common, crypto: AppleCrypto.self)
        }
        let merged = VaultMerge.merge(contents, remote)
        let cloudIsEmpty = try syncVault.load() == nil
        if merged != remote || cloudIsEmpty {
            try syncVault.save(VaultSeal.seal(merged, key: common, crypto: AppleCrypto.self))
        }
        let deviceKey = try key.load().map { [UInt8]($0) }
        let rekey = previousKey != common || deviceKey != common
        // Rien de neuf pour cet appareil : son coffre est déjà à jour.
        if !isStored || merged != contents || rekey || !isSealed() {
            try vault.save(VaultSeal.seal(merged, key: common, crypto: AppleCrypto.self))
        }
        if rekey {
            guard let stored = try vault.load(),
                  (try? VaultSeal.openContents(stored, key: common, crypto: AppleCrypto.self)) == merged
            else { throw VaultSealError.unreadable }
            // La clé commune, gardée aussi sur l'appareil : le coffre reste lisible même
            // si la synchronisation est coupée depuis un autre appareil.
            try key.save(Data(common))
            try enclave.delete()
        }
        return Opened(contents: merged, key: common)
    }

    // MARK: Synchronisation iCloud

    /// Active la synchronisation pour tout le compte. Si un autre appareil l'a déjà
    /// activée, cet appareil la rejoint ; sinon la clé de ce coffre devient la clé
    /// commune et le coffre est copié dans le trousseau iCloud.
    @discardableResult
    func enableSync(_ opened: Opened) throws -> Opened {
        if let common = try syncKey.load().map({ [UInt8]($0) }) {
            return try commit(opened.contents, key: common, previousKey: opened.key)
        }
        let common = opened.key ?? BrocolisHasard.bytes(32)
        try syncKey.save(Data(common))
        guard try syncKey.load() == Data(common) else { throw VaultSealError.missingKey }
        return try commit(opened.contents, key: common, previousKey: opened.key)
    }

    /// Coupe la synchronisation pour tout le compte : le coffre et la clé d'iCloud sont
    /// effacés. Chaque appareil garde son coffre et la clé commune, sur l'appareil.
    func disableSync() throws {
        try syncVault.delete()
        try syncKey.delete()
    }

    // MARK: Secure Enclave

    /// Confie la clé du coffre à la Secure Enclave. La clé telle quelle n'est effacée
    /// qu'après que l'enclave a rendu la bonne clé, relue depuis le trousseau.
    /// `context` : déjà authentifié. Sans clé telle quelle, ou avec la synchronisation
    /// (la clé commune est dans le trousseau iCloud), rien à faire.
    func protect(context: LAContext) throws {
        guard !isSyncEnabled(), let plain = try key.load() else { return }
        let secret = [UInt8](plain)
        let record = try VaultEnclave.protect(secret, context: context, userPresence: enclaveUserPresence)
        try enclave.save(JSONEncoder().encode(record))
        guard let stored = try enclave.load(),
              let reread = try? JSONDecoder().decode(VaultEnclaveRecord.self, from: stored),
              let revealed = try? VaultEnclave.reveal(reread, context: context),
              revealed == secret
        else {
            try? enclave.delete()
            throw VaultEnclaveError.verification
        }
        try key.delete()
    }

    /// Rend la clé du coffre au trousseau (verrouillage biométrique coupé).
    /// `context` : déjà authentifié. Sans clé dans l'enclave, rien à faire.
    func unprotect(context: LAContext) throws {
        guard let data = try enclave.load() else { return }
        if try key.load() == nil {
            guard let record = try? JSONDecoder().decode(VaultEnclaveRecord.self, from: data) else {
                throw VaultEnclaveError.format
            }
            let secret = try VaultEnclave.reveal(record, context: context)
            try key.save(Data(secret))
            guard try key.load() == Data(secret) else { throw VaultEnclaveError.verification }
        }
        try enclave.delete()
    }

    /// Efface le coffre et sa clé, sous toutes ses formes, y compris dans iCloud : la
    /// synchronisation est alors coupée pour tous les appareils, qui gardent leur coffre.
    func erase() throws {
        try vault.delete()
        try key.delete()
        try enclave.delete()
        try disableSync()
    }
}
