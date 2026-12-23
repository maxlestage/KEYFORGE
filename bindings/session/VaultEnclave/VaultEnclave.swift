import Foundation
import LocalAuthentication

// Les mêmes noms que Services/VaultEnclave.swift, qui a besoin de CryptoKit et de la puce. Aucune
// cryptographie ici : ce fichier n'est compilé que par le banc de Linux.

enum VaultEnclaveError: LocalizedError, Equatable {
    case unavailable, format, refused, verification

    var errorDescription: String? { "Secure Enclave simulée : \(self)" }
}

struct VaultEnclaveRecord: Codable, Equatable, Sendable {
    var version = 1
    var enclaveKey: Data
    var wrapped: Data
}

enum VaultEnclave {
    static let isAvailable = false

    static func protect(_ key: [UInt8], context: LAContext, userPresence: Bool = true) throws -> VaultEnclaveRecord {
        throw VaultEnclaveError.unavailable
    }

    static func reveal(_ record: VaultEnclaveRecord, context: LAContext) throws -> [UInt8] {
        throw VaultEnclaveError.refused
    }
}
