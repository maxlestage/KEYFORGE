import Foundation

// Ce qui passe à la ligne sans que rien n'y soit ajouté : iOS coupe sinon les mots trop longs par un tiret,
// qu'une adresse ou une clé n'a pas. À afficher seulement, jamais à copier.

extension String {
    /// Une clé ou une empreinte, qui passe à la ligne n'importe où.
    var breakable: String { map(String.init).joined(separator: "\u{200B}") }

    /// Une phrase de passe : trois mots ordinaires au moins, collés par autre chose que des lettres.
    var looksLikeWords: Bool {
        let words = split { !$0.isLetter }
        return words.count >= 3 && words.allSatisfy { (3...12).contains($0.count) }
    }

    /// Une valeur, un nom d'utilisateur ou un texte libre : seule, elle passe à la ligne n'importe où.
    var withBreakableKeys: String { contains(where: \.isWhitespace) ? withBreakableAddresses : breakable }

    /// Une phrase ou un titre : ses adresses et ses mots démesurés passent à la ligne n'importe où, les autres
    /// se coupent comme d'habitude.
    var withBreakableAddresses: String {
        var result = "", word = ""
        func close() {
            result += word.count > 20 || word.looksLikeAddress ? word.breakable : word
            word = ""
        }
        for character in self {
            if character.isWhitespace { close(); result.append(character) } else { word.append(character) }
        }
        close()
        return result
    }

    /// `ada@example.com`, `banque.example` ; pas la fin d'une phrase, ni un nombre à virgule.
    private var looksLikeAddress: Bool { contains("@") || (count > 8 && dropFirst().dropLast().contains(".")) }
}
