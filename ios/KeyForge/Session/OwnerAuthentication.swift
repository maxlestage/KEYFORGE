import Foundation

/// Ce qu'une authentification réussie permet : ouvrir les clés gardées par la Secure Enclave, sans
/// rien redemander.
struct OwnerGrant: @unchecked Sendable {
    /// Ouvre et enveloppe les clés. `nil` : personne n'a été authentifié.
    var protector: (any KeyProtector)?
    /// Vrai si les clés neuves doivent être confiées à la Secure Enclave.
    var wrapsKeys = false

    /// Le coffre s'ouvre sans rien demander.
    static let none = OwnerGrant()

    /// Ce qui enveloppe les clés neuves ; `nil` : elles sont rangées telles quelles.
    var wrapper: (any KeyProtector)? { wrapsKeys ? protector : nil }
}

/// Face ID, Touch ID ou le code. Un protocole, pour que les tests s'en passent.
protocol OwnerAuthentication: Sendable {
    /// Vrai si la Secure Enclave peut garder les clés : la puce existe, et l'appareil a un code.
    var canProtectKeys: Bool { get }
    /// Une seule demande. `nil` : refusée. Un appareil sans code n'a rien à demander et accepte.
    func authenticate(reason: String) async -> (any KeyProtector)?
}

struct DeviceOwner: OwnerAuthentication {
    var canProtectKeys: Bool { VaultEnclave.isAvailable }

    func authenticate(reason: String) async -> (any KeyProtector)? {
        await EnclaveProtector.authenticate(reason: reason)
    }
}
