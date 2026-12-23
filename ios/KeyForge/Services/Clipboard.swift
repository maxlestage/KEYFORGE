import UIKit
import UniformTypeIdentifiers

@MainActor
enum Clipboard {
    /// Copie un secret comme le veut la politique de confidentialité : il reste sur cet appareil si elle
    /// le dit (pas de presse-papiers universel), et disparaît au bout du délai choisi.
    static func copy(_ secret: SecretString, policy: PrivacyPolicy) {
        write(secret.value, [
            .localOnly: policy.clipboardLocalOnly,
            .expirationDate: clipboardExpiry(policy: policy, copiedAt: Date()),
        ])
    }

    /// Copie ce qui n'est pas secret : un nom d'utilisateur, une clé publique, un message chiffré. Il
    /// reste jusqu'à la prochaine copie, sur cet appareil.
    static func copyPublic(_ text: String) {
        write(text, [.localOnly: true])
    }

    private static func write(_ text: String, _ options: [UIPasteboard.OptionsKey: Any]) {
        UIPasteboard.general.setItems([[UTType.plainText.identifier: text]], options: options)
    }
}
