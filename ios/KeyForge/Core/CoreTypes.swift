//
//  CoreTypes.swift
//  KeyForge
//
//  Ce que l'API produite du cœur Rust (Generated/keyforge_ffi.swift) attend de Swift : les deux
//  types qui portent un secret, et l'accès aux erreurs.
//

import Foundation

/// Un texte secret. Imprimé, interpolé ou inspecté, il ne montre rien : sa valeur se demande par son
/// nom. Swift ne sait pas effacer un `String` de la mémoire : ne pas le garder plus que nécessaire.
public struct SecretString: Hashable, Sendable, ExpressibleByStringLiteral {
    public var value: String

    public init(_ value: String) {
        self.value = value
    }

    public init(stringLiteral value: String) {
        self.value = value
    }

    public var isEmpty: Bool { value.isEmpty }

    /// Octet par octet : pour Swift, « é » d'un caractère ou de deux est le même texte ; pour un site,
    /// ce sont deux mots de passe.
    public static func == (left: SecretString, right: SecretString) -> Bool {
        left.value.utf8.elementsEqual(right.value.utf8)
    }

    public func hash(into hasher: inout Hasher) {
        value.utf8.forEach { hasher.combine($0) }
    }
}

/// Des octets secrets : une clé.
public struct SecretBytes: Hashable, Sendable {
    public var value: Data

    public init(_ value: Data) {
        self.value = value
    }

    public var isEmpty: Bool { value.isEmpty }
}

extension Data {
    /// Remet ces octets à zéro. N'efface que ce qui n'appartient à personne d'autre : partagés, ils sont
    /// d'abord recopiés, et l'autre garde les siens intacts. Au mieux, donc, jamais au risque d'une clé en usage.
    public mutating func wipe() { resetBytes(in: startIndex..<endIndex) }
}

extension SecretString: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    public var description: String { "[secret]" }
    public var debugDescription: String { description }
    public var customMirror: Mirror { Mirror(self, children: []) }
}

extension SecretBytes: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    public var description: String { "[secret]" }
    public var debugDescription: String { description }
    public var customMirror: Mirror { Mirror(self, children: []) }
}

/// `catch let error as KeyForgeError where error.code == .wrongKey`
extension KeyForgeError: LocalizedError {
    /// Ce que l'app peut faire de l'échec.
    public var code: ErrorCode {
        switch self { case .Core(let code, _): code }
    }

    /// Une phrase en français, sans secret, à montrer telle quelle.
    public var message: String {
        switch self { case .Core(_, let message): message }
    }

    /// La même phrase, telle qu'un écran la montre : avec sa majuscule.
    public var errorDescription: String? { message.prefix(1).uppercased() + message.dropFirst() }
}

// Pour `ForEach` et `List`.
extension VaultSummary: Identifiable {}
extension Item: Identifiable {}
extension ItemSummary: Identifiable {}
extension RevisionSummary: Identifiable {}
extension AutofillEntry: Identifiable {}
extension BackupRecord: Identifiable {}
extension ProjectSummary: Identifiable {}
extension IdentitySummary: Identifiable {}
extension ContactSummary: Identifiable {}
extension ShareSessionSummary: Identifiable {}
extension JournalEntry: Identifiable {}
