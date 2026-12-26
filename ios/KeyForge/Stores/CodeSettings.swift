import Foundation

/// Ce qu'un site dit d'un code à côté de sa clé secrète, quand il ne donne ni QR code ni lien.
struct CodeSettings: Equatable, Sendable {
    var algorithm = OtpAlgorithm.sha1
    var digits: UInt8 = 6
    var isCounter = false
    /// En secondes, tel que saisi.
    var period = "30"
    /// Celui du prochain code, tel que saisi.
    var counter = "0"

    /// Vrai pour une clé seule : un lien porte déjà ses réglages.
    static func apply(to text: SecretString) -> Bool { !text.isBlank && !text.value.contains("://") }

    /// Ce qui se range : le lien complet de cette clé. Un lien, ou une clé aux réglages habituels, reste
    /// tel quel.
    func link(for text: SecretString) throws -> SecretString {
        guard self != CodeSettings(), Self.apply(to: text) else { return text }
        return try otpLink(secret: text, algorithm: algorithm, kind: kind, digits: digits)
    }

    private var kind: OtpKind {
        get throws {
            if isCounter {
                guard let counter = UInt64(counter.trimmed) else {
                    throw Self.refused("Le compteur est un nombre entier\u{A0}: 0 si le site ne dit rien.")
                }
                return .hotp(counter: counter)
            }
            guard let period = UInt32(period.trimmed), 5...300 ~= period else {
                throw Self.refused("La période va de 5 à 300 secondes.")
            }
            return .totp(period: period)
        }
    }

    private static func refused(_ message: String) -> KeyForgeError { .Core(code: .invalid, message: message) }

    /// « SHA-1 · 6 chiffres · 30 s ».
    var summary: String {
        codeSummary(algorithm.label, digits, isCounter ? nil : period.trimmed.isEmpty ? "…" : period.trimmed)
    }
}

extension OtpAlgorithm {
    var label: String {
        switch self {
        case .sha1: "SHA-1"
        case .sha256: "SHA-256"
        case .sha512: "SHA-512"
        }
    }
}

extension OtpDetails {
    /// Le même résumé, pour un code rangé.
    var summary: String {
        codeSummary(algorithm.replacingOccurrences(of: "SHA", with: "SHA-"), digits, period.map(String.init))
    }
}

/// `period` nul : à compteur.
private func codeSummary(_ algorithm: String, _ digits: UInt8, _ period: String?) -> String {
    // Moins de six : un code de Steam, qui a des lettres.
    let length = "\(digits)\u{A0}\(digits < 6 ? "caractères" : "chiffres")"
    return [algorithm, length, period.map { "\($0)\u{A0}s" } ?? "à compteur"].joined(separator: " · ")
}
