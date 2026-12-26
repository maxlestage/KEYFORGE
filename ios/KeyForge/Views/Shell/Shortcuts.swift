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
/// doit rien faire en cachette.
struct ShortcutButton: View {
    let title: String
    let key: KeyEquivalent
    let action: () -> Void
    @State private var isOnScreen = false

    var body: some View {
        Button(title, action: action)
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

    /// Un compte rendu ou une proposition couvre l'app : elle attend dessous.
    private var isBehind: Bool { vault.upgradeReport != nil || vault.copyReport != nil || vault.leftCopy != nil }

    var body: some View {
        ZStack {
            ForEach(Array(destinations.prefix(9).enumerated()), id: \.element) { index, destination in
                ShortcutButton(title: destination.title, key: KeyEquivalent(Character("\(index + 1)"))) {
                    unlessBusy { navigation.destination = destination }
                }
            }
            ShortcutButton(title: "Ajouter un identifiant", key: "n") { unlessBusy { navigation.open(.newItem(.login)) } }
            // Verrouiller ne perd rien : une saisie en cours reste dans sa feuille.
            ShortcutButton(title: "Verrouiller le coffre", key: "l") { vault.lock() }
                .disabled(!vault.isOpen)
        }
        .disabled(isBehind)
    }

    /// Rien ne bouge sous une feuille ou une question ouverte.
    private func unlessBusy(_ action: () -> Void) {
        if !UIApplication.shared.isPresenting { action() }
    }
}
