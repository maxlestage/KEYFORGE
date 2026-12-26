import SwiftUI

// L'ajout d'une liste : en bas à droite, à portée du pouce, sur iPhone ; dans la barre du haut sur iPad.

extension EnvironmentValues {
    /// Vrai sur iPhone : l'iPad a une barre latérale, et ses boutons en haut.
    var addsLow: Bool { toggleSidebar == nil }
}

/// Le signe « plus » du bouton d'ajout, selon sa place.
struct AddLabel: View {
    @Environment(\.addsLow) private var isLow

    var body: some View {
        if isLow {
            // Une taille fixe, comme celle des onglets au-dessus desquels il se pose.
            Image(systemName: "plus")
                .font(.system(size: 24, weight: .bold))
                .foregroundStyle(Color.onAccent)
                .frame(width: 60, height: 60)
                .background(Circle().fill(Theme.ember))
                .shadow(color: .shadow, radius: 8, y: 4)
                .contentShape(Circle())
        } else {
            Image(systemName: "plus.circle.fill").font(.title3)
        }
    }
}

extension View {
    /// Pose un bouton en bas à droite d'une liste, dans un `safeAreaInset`.
    func lowAction() -> some View {
        padding(.trailing, 20).padding(.bottom, 12).frame(maxWidth: .infinity, alignment: .trailing)
    }
}
