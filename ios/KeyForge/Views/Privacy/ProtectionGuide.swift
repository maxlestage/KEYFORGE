import Foundation

/// Ce qui protège quoi : une phrase pour tous, puis les algorithmes exacts, tels que le cœur et l'app les
/// emploient (contrat, § 3 à 11). À tenir à jour avec eux.
struct Protection: Identifiable, Equatable, Sendable {
    var id: String { title }
    var title: String
    var symbol: String
    /// En langage simple.
    var plain: String
    /// Les algorithmes et leurs tailles.
    var algorithms: String

    static let all = [
        Protection(
            title: "Vos entrées", symbol: "key.fill",
            plain: "Chaque entrée est chiffrée à part, titre et site compris. Le chiffrement dit aussi si elle a été modifiée, échangée avec une autre ou remise à une ancienne version.",
            algorithms: "XChaCha20-Poly1305\u{A0}: clé de 256\u{A0}bits, nonce aléatoire de 192\u{A0}bits. Un manifeste scellé porte l'empreinte SHA-256 de chaque enregistrement."
        ),
        Protection(
            title: "Vos fichiers joints", symbol: "doc.fill",
            plain: "Chaque fichier a sa propre clé, rangée dans le coffre. Il est chiffré par morceaux\u{A0}: un morceau manquant ou déplacé se voit.",
            algorithms: "XChaCha20-Poly1305 par blocs de 64\u{A0}Kio, construction STREAM, une clé de 256\u{A0}bits par fichier."
        ),
        Protection(
            title: "Les clés du coffre", symbol: "cpu.fill",
            plain: "Une clé maîtresse ouvre les clés de chaque coffre. Avec le verrouillage biométrique, elle est elle-même enfermée par la puce de sécurité de l'appareil, qui ne la rend qu'à vous.",
            algorithms: "Clés aléatoires de 256\u{A0}bits, enveloppées par XChaCha20-Poly1305. Secure Enclave\u{A0}: ECDH P-256, HKDF-SHA-256, AES-256-GCM. La clé P-256 ne quitte jamais la puce."
        ),
        Protection(
            title: "Vos sauvegardes", symbol: "externaldrive.fill",
            plain: "Votre phrase protège la clé du fichier. Elle passe d'abord par un calcul volontairement lent et gourmand en mémoire, qui ralentit d'autant celui qui essaierait des millions de phrases.",
            algorithms: "Argon2id (64\u{A0}Mio, 3 passes) et AES-256-GCM pour la clé, au format Brocolis. XChaCha20-Poly1305 en flux pour le contenu, et une empreinte SHA-256 par section."
        ),
        Protection(
            title: "Vos messages Brocolis", symbol: "paperplane.fill",
            plain: "Un secret envoyé ne s'ouvre que chez son destinataire. Deux protections se superposent\u{A0}: il faudrait casser les deux, y compris avec un ordinateur quantique.",
            algorithms: "Protocole Brocolis v4\u{A0}: X25519 et ML-KEM-768 à chaque tour, HKDF-SHA-256, AES-256-GCM. Paquets de clés signés par Ed25519."
        ),
        Protection(
            title: "La copie d'iCloud", symbol: "icloud.fill",
            plain: "Si vous l'activez, chaque élément est chiffré par KeyForge avant d'entrer dans votre trousseau iCloud, qu'Apple chiffre à son tour de bout en bout. Le coffre de l'appareil garde ses propres clés.",
            algorithms: "XChaCha20-Poly1305, clé de synchronisation de 256\u{A0}bits propre à cet usage. Noms opaques dérivés par HKDF-SHA-256, tailles arrondies."
        ),
        Protection(
            title: "Le remplissage automatique", symbol: "rectangle.and.pencil.and.ellipsis",
            plain: "L'extension ne voit jamais le coffre. Elle reçoit une copie de ce qui sert à se connecter, sous une clé à part qui n'ouvre rien d'autre.",
            algorithms: "XChaCha20-Poly1305, clé de 256\u{A0}bits distincte des clés maîtresses, dans le trousseau partagé avec l'extension."
        ),
        Protection(
            title: "Vos identités et passkeys", symbol: "person.badge.key.fill",
            plain: "Les clés privées sont rangées sous une seconde clé maîtresse, distincte de celle du coffre.",
            algorithms: "SSH\u{A0}: Ed25519 ou ECDSA P-256. Signature\u{A0}: Ed25519. Passkeys\u{A0}: ECDSA P-256 avec SHA-256 (ES256)."
        ),
        Protection(
            title: "Vos codes de validation", symbol: "clock.badge.checkmark.fill",
            plain: "Le code est calculé ici, à partir de l'heure de l'appareil. L'algorithme est celui que le site impose.",
            algorithms: "TOTP (RFC 6238) et HOTP (RFC 4226), avec HMAC-SHA-1, SHA-256 ou SHA-512 selon le site."
        ),
        Protection(
            title: "Le hasard", symbol: "dice.fill",
            plain: "Clés et mots de passe viennent du générateur du système, prévu pour la cryptographie. Aucun caractère n'est favorisé.",
            algorithms: "Générateur aléatoire d'iOS, tirage uniforme par rejet."
        ),
    ]

    /// Ce que le chiffrement ne peut pas faire.
    static let limits = [
        "Un appareil déverrouillé et prêté, coffre ouvert, montre ce qu'il contient. Les délais de verrouillage limitent ce risque.",
        "Un appareil compromis par un logiciel espion peut lire ce que vous affichez ou tapez.",
        "Une phrase de sauvegarde courte ou connue affaiblit le fichier. Personne, pas même KeyForge, ne peut la retrouver.",
        "Une fois rempli ou copié, un mot de passe appartient au site ou à l'app qui l'a reçu.",
    ]
}

extension KeyProtection {
    var title: String {
        switch self {
        case .secureEnclave: "Gardées par la Secure Enclave"
        case .keychain: "Dans le trousseau de cet appareil"
        case .none: "Pas encore de clés"
        }
    }

    /// `problem` : pourquoi elles n'ont pas pu rejoindre la puce.
    func explanation(isLockOn: Bool, problem: String?) -> String {
        switch self {
        case .secureEnclave:
            "La puce de sécurité de l'appareil ne les libère qu'après Face ID, Touch ID ou votre code. Copier le trousseau ne suffirait pas à ouvrir le coffre."
        case .keychain:
            if let problem {
                problem
            } else if isLockOn {
                "Elles rejoindront la Secure Enclave à la prochaine ouverture du coffre."
            } else {
                "Elles ne quittent pas cet appareil, et ne se lisent que lorsqu'il est déverrouillé. Activez le verrouillage biométrique, dans Confidentialité, pour les confier à la Secure Enclave."
            }
        case .none:
            "Elles sont tirées au sort à la création du coffre."
        }
    }
}
