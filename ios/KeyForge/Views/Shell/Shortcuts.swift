import SwiftUI

// Le clavier d'un iPad, ou celui qu'on relie à un iPhone.

extension UIApplication {
    /// Vrai si une feuille ou une question est ouverte : changer d'écran la fermerait, avec sa saisie.
    var isPresenting: Bool {
        connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }
            .contains { $0.rootViewController?.presentedViewController != nil }
    }
}

/// Un raccourci sans bouton à l'écran, avec la touche Commande. iOS dit son titre quand on la tient.
///
/// Il ne répond que là où il se voit : un écran gardé par la barre latérale, ou recouvert par une fiche, ne
/// doit rien faire en cachette. Rien ne bouge non plus sous une feuille ou une question ouverte.
struct ShortcutButton: View {
    let title: String
    let key: KeyEquivalent
    /// Sous une feuille, à la place de l'action : le dire, si l'on pouvait croire qu'elle a eu lieu.
    var whenBusy: () -> Void = {}
    let action: () -> Void
    @State private var isOnScreen = false

    var body: some View {
        Button(title) { if UIApplication.shared.isPresenting { whenBusy() } else { action() } }
            .keyboardShortcut(key)
            .disabled(!isOnScreen)
            .opacity(0)
            .frame(width: 0, height: 0)
            .accessibilityHidden(true)
            .onAppear { isOnScreen = true }
            .onDisappear { isOnScreen = false }
    }
}

/// Les raccourcis de toute l'app : ses destinations, ajouter, verrouiller.
struct ShellShortcuts: View {
    let destinations: [AppDestination]
    @Environment(AppNavigation.self) private var navigation
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts

    /// Un compte rendu ou une proposition couvre l'app : elle attend dessous.
    private var isBehind: Bool { vault.upgradeReport != nil || vault.copyReport != nil || vault.leftCopy != nil }

    var body: some View {
        ZStack {
            ForEach(Array(destinations.prefix(9).enumerated()), id: \.element) { index, destination in
                ShortcutButton(title: destination.title, key: KeyEquivalent(Character("\(index + 1)"))) {
                    navigation.destination = destination
                }
            }
            ShortcutButton(title: "Ajouter un identifiant", key: "n") { navigation.open(.newItem(.login)) }
            // Verrouiller referme les feuilles du coffre, avec leur saisie.
            ShortcutButton(title: "Verrouiller le coffre", key: "l", whenBusy: {
                toasts.show("Coffre encore ouvert\u{A0}: fermez d'abord cette feuille", symbol: "lock.open.fill")
            }) { vault.lock() }
                .disabled(!vault.isOpen)
        }
        .disabled(isBehind)
    }
}
