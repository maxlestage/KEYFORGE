import Foundation

/// Deux empreintes côte à côte : celle que KeyForge calcule sur le paquet reçu, et celle que son
/// propriétaire lit sur son écran.
struct FingerprintComparison: Equatable {
    enum Verdict: Equatable {
        /// Pas encore lu, ou pas en entier.
        case missing
        case same
        case different
    }

    /// Quatre caractères de chaque côté.
    struct Block: Equatable, Identifiable {
        var id: Int
        var expected: String
        var read: String
        var verdict: Verdict
    }

    let blocks: [Block]
    /// Ce qui a été lu, dans la forme de KeyForge : l'empreinte à donner au cœur.
    let read: String

    init(expected: String, read: String) {
        let left = Self.split(expected), right = Self.split(read)
        self.read = right.joined(separator: "-")
        blocks = (0..<max(left.count, right.count)).map { index in
            let ours = index < left.count ? left[index] : "", theirs = index < right.count ? right[index] : ""
            let verdict: Verdict = if ours == theirs {
                .same
            } else if ours.hasPrefix(theirs) {
                .missing
            } else {
                .different
            }
            return Block(id: index, expected: ours, read: theirs, verdict: verdict)
        }
    }

    var isSame: Bool { !blocks.isEmpty && blocks.allSatisfy { $0.verdict == .same } }
    var isDifferent: Bool { blocks.contains { $0.verdict == .different } }

    /// Une empreinte est en hexadécimal : une lettre O ou I ne peut être qu'un zéro ou un un mal lu.
    static func split(_ text: String) -> [String] {
        let digits = text.uppercased().compactMap { character -> Character? in
            switch character {
            case "O": "0"
            case "I", "L": "1"
            case "0"..."9", "A"..."F": character
            default: nil
            }
        }
        return stride(from: 0, to: digits.count, by: 4).map { String(digits[$0..<min($0 + 4, digits.count)]) }
    }
}
